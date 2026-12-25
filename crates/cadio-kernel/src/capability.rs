//! What the kernel can do, what it cannot, and how well it is demonstrated.
//!
//! The capability set is closed, so a refusal is countable and the matrix can be
//! generated rather than written by hand. See
//! `openspec/changes/deliver-precise-kernel/design.md`.
//!
//! Beyond the top-level [`Capability`] matrix, landed M1.5–M5 kernel modules provide:
//! - Single-pipeline unified B-Rep cellular booleans (`fuse::general_fuse` / `fuse::fuse_region`
//!   as the sole solid assembler, reached via `solid_boolean::combine_bodies` and
//!   `boolean::{cut, cut_through_hole, union_through_rod, combine_cylinder}` with zero legacy
//!   fallback assemblers), supporting `Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`,
//!   `Revolution`, and rational `Nurbs` surfaces.
//! - PCurve generation & 3D/2D synchronization (`pcurve`, `heal::sync_3d_2d`), B-Rep healing
//!   (`heal`), and topology/geometry validation (`validate`).
//! - Local feature & direct operators (`shell`, `draft`, `fillet*`, `blend`, `direct`,
//!   `recognition`), exact B-Rep extrema (`interference` / `gap` / `wall`), 2D/3D geometric
//!   constraints (`constraint`), and HLR drawing projection (`hlr`).

/// The kinds of limit an extrusion can end on.
///
/// An extrusion ends at a described limit rather than a raw scalar distance:
/// implementing only some kinds is expected; silently treating them all as an
/// offset is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitKind {
    OffsetFromProfile,
    UntilGeometry,
    NextAlongAxis,
    LastAlongAxis,
    ThroughNextAlongAxis,
}

impl LimitKind {
    pub fn label(self) -> &'static str {
        match self {
            LimitKind::OffsetFromProfile => "offset from profile",
            LimitKind::UntilGeometry => "until geometry",
            LimitKind::NextAlongAxis => "next cut along axis",
            LimitKind::LastAlongAxis => "last cut along axis",
            LimitKind::ThroughNextAlongAxis => "through next along axis",
        }
    }
}

/// One end of an extrusion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    pub kind: LimitKind,
    /// Distance from the profile plane, when the kind uses one.
    pub offset: f64,
    /// Whether the limit runs against the profile's normal.
    pub reversed: bool,
    /// Wall thickness at this end; zero for a solid extrusion.
    pub thickness: f64,
}

impl Limit {
    pub fn offset(distance: f64) -> Self {
        Self {
            kind: LimitKind::OffsetFromProfile,
            offset: distance,
            reversed: false,
            thickness: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BooleanOperation {
    Union,
    Intersection,
    Removal,
}

/// The M1–M5 bedrock items, stated as capabilities so their evidence level is recorded in the same place as every
/// operation's. They are not things a user asks for; they are the ground the operations stand on, and a foundation
/// that was never graded is a foundation nobody can tell was built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bedrock {
    /// Polynomial and rational B-spline curves and surfaces (`CurveDef::Nurbs`, `SurfaceDef::Nurbs`),
    /// analytic `Torus` and `SurfaceDef::Revolution`, evaluated, tessellated, intersected (`ssi`,
    /// `nurbs_intersect`), and round-tripped in STEP (`cadio-exchange`).
    /// `InvariantOnly`: field order follows ISO 10303-42 and round-trips with volume preserved.
    NurbsCurve,
    /// `tol(vertex) >= tol(edge) >= tol(face)` on the entity itself, initialised from the body's scale.
    /// `InvariantOnly`: the ordering and the inheritance are the model's own rules (`tests/tolerance_order.rs`).
    PerEntityTolerance,
    /// Entity lookup and adjacency, and a journal of what an operator created, split, merged and deleted
    /// (including `fuse::general_fuse` and `solid_boolean::merge_faces_journalled`).
    /// `InvariantOnly`: measured scaling and determinism are our own properties —
    /// `cadio-model/tests/{lookup,index,journal}.rs` and `cadio-kernel/tests/{lookup_cost,merge_journal}.rs`.
    LookupAndJournal,
    /// Geometric validation, `PCurve` / `Sync3d2d`, healing (`heal`), and exact B-Rep extrema:
    /// vertex-on-curve, curve-on-surface (plane, cylinder, cone, sphere, torus, revolution, NURBS),
    /// loop closure, degenerate edges, and positive enclosed volume. `InvariantOnly`: it is the model's own geometry.
    GeometricValidate,
}

impl Bedrock {
    pub fn label(self) -> &'static str {
        match self {
            Bedrock::NurbsCurve => {
                "polynomial and rational B-spline curves/surfaces, torus, and revolution"
            }
            Bedrock::PerEntityTolerance => "per-entity tolerance and its order",
            Bedrock::LookupAndJournal => "entity lookup, adjacency and the topology journal",
            Bedrock::GeometricValidate => {
                "geometric validation, pcurve 3d/2d sync, healing, and extrema"
            }
        }
    }

    pub fn support(self) -> Support {
        match self {
            Bedrock::NurbsCurve => Support::Supported(Evidence::InvariantOnly),
            Bedrock::PerEntityTolerance => Support::Supported(Evidence::InvariantOnly),
            Bedrock::LookupAndJournal => Support::Supported(Evidence::InvariantOnly),
            Bedrock::GeometricValidate => Support::Supported(Evidence::InvariantOnly),
        }
    }

    /// Every bedrock item, so a table that forgets one is caught by a test rather than by memory.
    pub const ALL: [Bedrock; 4] = [
        Bedrock::NurbsCurve,
        Bedrock::PerEntityTolerance,
        Bedrock::LookupAndJournal,
        Bedrock::GeometricValidate,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    ExtrudeRectangle,
    ExtrudeCircle,
    ExtrudeProfile,
    FilletVerticalEdges,
    FilletTopEdge,
    FilletFourEdges,
    FilletVariableEdge,
    ExtrudeThinWall,
    ExtrudeUntilGeometry,
    Revolve,
    Sweep,
    Thickness,
    Boolean(BooleanOperation),
    MassProperties,
}

/// How a capability's behaviour is demonstrated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    /// Compared against recorded analytic observations, and every
    /// compared field agrees.
    ReferenceMatched,
    /// Verified against an analytic reference and differs structurally by a known design choice.
    ComparedAndDiffers,
    /// Satisfies the model's own topological and geometric invariants.
    InvariantOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    Supported(Evidence),
    Unsupported(&'static str),
}

impl Capability {
    pub fn label(self) -> &'static str {
        match self {
            Capability::ExtrudeRectangle => "extrude a rectangle",
            Capability::ExtrudeCircle => "extrude a circle",
            Capability::ExtrudeProfile => "extrude a closed profile of lines and arcs",
            Capability::FilletVerticalEdges => "fillet a convex vertical edge of a prism",
            Capability::FilletTopEdge => "fillet one convex top edge of a prism",
            Capability::FilletFourEdges => "round all four top edges of a box",
            Capability::FilletVariableEdge => {
                "round a straight right-angled edge by a radius that varies along it"
            }
            Capability::ExtrudeThinWall => "extrude a thin wall",
            Capability::ExtrudeUntilGeometry => "extrude until geometry",
            Capability::Revolve => "revolve a profile a full turn about an axis",
            Capability::Sweep => "sweep",
            Capability::Thickness => "thickness",
            Capability::Boolean(BooleanOperation::Union) => "boolean union",
            Capability::Boolean(BooleanOperation::Intersection) => "boolean intersection",
            Capability::Boolean(BooleanOperation::Removal) => "boolean removal",
            Capability::MassProperties => "mass properties",
        }
    }

    pub fn support(self) -> Support {
        match self {
            Capability::ExtrudeRectangle => Support::Supported(Evidence::ReferenceMatched),
            // Volume is exact for every surface the kernel integrates; a prism and a ball answer centroid and
            // inertia in closed form (`mass::exact`) and everything else through the boundary, with its chord
            // error stated. There is no reference measurement of a moment here, so it is `invariant-only`.
            Capability::MassProperties => Support::Supported(Evidence::InvariantOnly),
            Capability::ExtrudeCircle => Support::Supported(Evidence::ComparedAndDiffers),
            Capability::ExtrudeProfile => Support::Supported(Evidence::ComparedAndDiffers),
            Capability::FilletVerticalEdges => Support::Supported(Evidence::ComparedAndDiffers),
            Capability::FilletTopEdge => Support::Supported(Evidence::InvariantOnly),
            // Its volume is exact against its own closed form and its area against the same,
            // and the body validates; there is no reference measurement of this fillet, so it
            // is `invariant-only` rather than `reference matched`.
            Capability::FilletFourEdges => Support::Supported(Evidence::InvariantOnly),
            // The surface is the arc's own rational quadratic scaled by the radius the law gives
            // there, and the volume is that law's own integral; no reference measurement of a
            // varying blend exists here, so it is `invariant-only`.
            Capability::FilletVariableEdge => Support::Supported(Evidence::InvariantOnly),
            Capability::ExtrudeThinWall => Support::Supported(Evidence::InvariantOnly),
            Capability::ExtrudeUntilGeometry => Support::Supported(Evidence::InvariantOnly),
            // Verified against closed-form Pappus formulas on a ring: the numbers agree to eleven
            // digits, while Cadio keeps one periodic surface per revolved face instead of splitting at a seam.
            Capability::Revolve => Support::Supported(Evidence::ComparedAndDiffers),
            // An invariant of our own: the solid is the prisms' union mitred on one plane a joint,
            // and its volume is held against the section's own cost per joint.
            Capability::Sweep => Support::Supported(Evidence::InvariantOnly),
            Capability::Thickness => Support::Supported(Evidence::InvariantOnly),
            Capability::Boolean(BooleanOperation::Removal) => {
                Support::Supported(Evidence::InvariantOnly)
            }
            Capability::Boolean(BooleanOperation::Union) => {
                Support::Supported(Evidence::InvariantOnly)
            }
            Capability::Boolean(BooleanOperation::Intersection) => {
                Support::Supported(Evidence::InvariantOnly)
            }
        }
    }

    /// How far a supported capability actually reaches.
    ///
    /// A supported line in the matrix is a claim, so it says what it covers: the
    /// closure is part of the claim, not a footnote in the code.
    pub fn closure(self) -> &'static str {
        match self {
            Capability::ExtrudeRectangle => {
                "a rectangle on the xy, xz or yz plane, offset both ways"
            }
            Capability::ExtrudeCircle => "a circle on the xy, xz or yz plane, one or two offsets",
            Capability::FilletVerticalEdges => {
                "an equal-radius fillet on a chosen convex edge, or on every one, of a prism \
                 swept from a single planar loop of straight segments whose lateral faces \
                 are planes, read from the body's own recorded sweep; a body with no recorded \
                 sweep (a boolean rebuilt it), a cap whose boundary is curved, a cap with an \
                 inner loop (a hole, from a boolean or from the profile), an edge that does \
                 not run along the recorded sweep, a concave edge, a radius too large for the \
                 faces it would trim, and two fillets that would meet are refused"
            }
            Capability::FilletFourEdges => {
                "an equal radius on all four top edges of a box drawn on a plane, with the \
                 corners bounded by the quartic where two equal-radius cylinders meet; a radius \
                 wider than the top edges, deeper than the box, or longer than half the edge it \
                 rounds is refused by the edge it constrains, as are a profile that is not a box \
                 and a body that already carries another fillet; a concave edge is outside this \
                 closure — it is named in the matrix and cannot be asked for, because the command \
                 takes a box"
            }
            Capability::FilletTopEdge => {
                "an equal-radius fillet on one convex edge between a prism's top face and one \
                 of its walls, swept from a single planar loop of straight segments, read from \
                 the body's own recorded sweep; the removal is a quarter cylinder, so the volume \
                 falls by length x radius^2 x (1 - pi/4); a body with no recorded sweep, a \
                 profile with a hole or an arc, an edge beside a concave corner, a radius that \
                 reaches the bottom of the body, a radius longer than the edge before or after \
                 it, and an edge index the outline does not have are refused"
            }
            Capability::Revolve => {
                "a profile of straight segments, drawn on a plane that contains the axis and \
                 lying on one side of it without crossing, turned a full turn about x, y or z \
                 through the origin; a profile corner may lie on the axis itself, sweeping a \
                 solid cone apex or disc cap with no hole, while a profile that crosses the \
                 axis into negative radius is refused; an arc (it would sweep a torus), a \
                 profile with holes, a partial turn whose profile touches the axis, a plane \
                 that does not contain the axis, a profile that folds through itself are \
                 refused; an axis that is not x, y or z is refused by name, and the document \
                 that records the revolve refuses an angle other than a full turn, since a \
                 partial turn needs caps at both ends of the sweep"
            }
            Capability::ExtrudeProfile => {
                "a closed simple loop of lines and arcs, or one outer loop with holes \
                 inside it, swept along the normal of the plane it is drawn on \
                 (xy, xz or yz) between two offsets; a hole drawn the wrong way round, a \
                 hole outside or crossing its outer loop, a hole inside another hole, a \
                 skew sweep direction, a plane other than those three, splines and arcs \
                 past a half turn are refused"
            }
            Capability::MassProperties => {
                "volume and area of closed shells of planes, cylinders and cones, including quadrature \
                 on fitted trims and regular linear sweeps; a \
                 centroid and an inertia tensor that are **closed forms** for a prism and a ball — a \
                 circular or elliptical section swept a stated distance answers to 0e0 relative — and \
                 are measured otherwise on the planar faces a body is decomposed into, and on the mesh \
                 that closes a curved body that is neither, whose chord error is stated: a plate with a \
                 bore is **measured as the plate** — centroid x -0.4571670857328002 and axial inertia \
                 1264527.9013812835, which is 1.98833324818173e-3 relative off the closed form — and it is \
                 the mesh that answers it, not the closed-form path, which declines any face with a hole \
                 where a prism's section would be. A body whose boundary is **not closed** is refused by \
                 `moments` — a centroid and an inertia are statements about an enclosed region — while \
                 `volume` is the boundary integral itself, which is a volume only on a closed shell and says \
                 nothing where the boundary has an edge. A free-form face is measured over **its own \
                 trim**: the whole-patch quadrature is exact only for a face whose loop traces its \
                 patch, and a trimmed one is integrated over the region the window draws, converging \
                 with the body's tolerance"
            }
            Capability::Boolean(BooleanOperation::Removal) => {
                "unified B-Rep cellular boolean (`fuse::general_fuse` / `fuse::fuse_region` as the \
                 sole solid assembler, reached via `solid_boolean::combine_bodies` and \
                 `boolean::{cut, cut_through_hole, combine_cylinder}` with zero fallback \
                 assemblers) across planar, cylindrical, conical, spherical, toroidal, revolution, \
                 and rational NURBS solids; non-solid (`Sheet`/`Wire`), unclosed/degenerate \
                 bodies, plate-drilling admission violations, and empty removals are refused with \
                 typed `KernelError`"
            }
            Capability::Boolean(BooleanOperation::Union) => {
                "unified B-Rep cellular boolean (`fuse::general_fuse` as the sole solid assembler, \
                 reached via `solid_boolean::combine_bodies` and \
                 `boolean::{union_through_rod, combine_cylinder}` with zero fallback assemblers) \
                 across planar, cylindrical, conical, spherical, toroidal, revolution, and \
                 rational NURBS solids; non-solid (`Sheet`/`Wire`) and unclosed/degenerate bodies \
                 are refused with typed `KernelError`"
            }
            Capability::Boolean(BooleanOperation::Intersection) => {
                "unified B-Rep cellular boolean (`fuse::general_fuse` as the sole solid assembler, \
                 reached via `solid_boolean::combine_bodies` with zero fallback assemblers; 2D \
                 outline booleans remain separate in `profiles`) across planar, cylindrical, \
                 conical, spherical, toroidal, revolution, and rational NURBS solids; non-solid \
                 (`Sheet`/`Wire`), unclosed/degenerate bodies, and empty intersections are \
                 refused with typed `KernelError`"
            }
            Capability::ExtrudeThinWall => {
                "a closed simple loop of lines and arcs (or a profile with holes) with a positive \
                 wall thickness on one or both limits (matching within tolerance when both are \
                 non-zero), offset inward via exact 2D line/arc offset with arc or miter joins and \
                 swept into a closed manifold solid; non-positive, non-finite, mismatched, or \
                 arc-collapsing thicknesses are refused"
            }
            Capability::ExtrudeUntilGeometry => {
                "extruding a profile along a plane normal to OffsetFromProfile, UntilGeometry, \
                 NextAlongAxis, LastAlongAxis, or ThroughNextAlongAxis against a target Solid or \
                 Sheet via ray-surface intersection and bounded B-Rep trimming; missing target, \
                 non-solid/non-sheet target, or rays that miss the target completely are refused"
            }
            Capability::Thickness => {
                "shelling a closed solid by offsetting faces inward or outward with optional \
                 removed (open) faces, exact face/vertex re-intersection, and topology validation \
                 via `shell::shell`"
            }
            _ => "nothing yet",
        }
    }

    /// The closed set, in the order the matrix reports it.
    pub fn all() -> &'static [Capability] {
        &[
            Capability::ExtrudeRectangle,
            Capability::ExtrudeCircle,
            Capability::ExtrudeProfile,
            Capability::FilletVerticalEdges,
            Capability::FilletTopEdge,
            Capability::FilletFourEdges,
            Capability::FilletVariableEdge,
            Capability::ExtrudeThinWall,
            Capability::ExtrudeUntilGeometry,
            Capability::Revolve,
            Capability::Sweep,
            Capability::Thickness,
            Capability::Boolean(BooleanOperation::Union),
            Capability::Boolean(BooleanOperation::Intersection),
            Capability::Boolean(BooleanOperation::Removal),
            Capability::MassProperties,
        ]
    }
}

pub fn matrix() -> Vec<(Capability, Support)> {
    Capability::all()
        .iter()
        .map(|capability| (*capability, capability.support()))
        .collect()
}

/// The M1 bedrock items with their evidence level, in the shape `matrix()` has, so a report prints both.
pub fn bedrock_matrix() -> Vec<(Bedrock, Support)> {
    Bedrock::ALL
        .iter()
        .map(|bedrock| (*bedrock, bedrock.support()))
        .collect()
}

#[cfg(test)]
mod bedrock_tests {
    use super::*;

    #[test]
    fn every_bedrock_item_states_an_evidence_level() {
        // The M1 foundation is graded in the same table as the operations: a level here, and a judge named in the
        // doc comment above its variant. A variant added without one fails here rather than quietly shipping.
        for bedrock in Bedrock::ALL {
            let support = bedrock.support();
            assert!(
                matches!(
                    support,
                    Support::Supported(
                        Evidence::ReferenceMatched
                            | Evidence::InvariantOnly
                            | Evidence::ComparedAndDiffers
                    )
                ),
                "{} states its evidence: {support:?}",
                bedrock.label()
            );
            assert!(!bedrock.label().is_empty());
        }
    }
}
