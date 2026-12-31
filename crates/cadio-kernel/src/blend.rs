//! General B-Rep edge blends: chamfering and filleting an edge, a chain, or a corner.
//!
//! These operators read the body's own topology — its faces, loops, coedges and vertices through
//! [`cadio_model::BodyIndex`], the surfaces its faces state, and the pcurves their rims state — and
//! never the profile a body was swept from. A boolean rebuilds a body and clears `Body::sweep`, and
//! the shape a blend produces is a property of the boundary it is given, not of how that boundary
//! was made; a blend that needed the profile would refuse every solid a boolean produced.
//!
//! The closure is stated as wide as the arithmetic reaches, and what is outside it is refused by
//! name rather than approximated:
//!
//! * a **straight edge between two planes** — convex or concave — cut back by a setback measured
//!   along each face from the edge, and joined by a plane (a chamfer) or by a cylinder tangent to
//!   both faces (a fillet). Every face beside the blend is trimmed: along the edge by a line
//!   parallel to it, and, at an end where the blend stops, by the cross-section arc that cuts the
//!   corner of the face the edge runs into.
//! * a **chain** of selected edges whose trims coincide at the shared vertex, so one cross-section
//!   serves both blend strips.
//! * a **three-edge corner** between three mutually orthogonal planes: each strip stops one radius
//!   (or one setback) short of the corner, and the corner is closed by one spherical octant — the
//!   surface the rolling ball itself is — or, for a chamfer, by the three rays the chamfer planes
//!   meet at.
//! * a **circular plane–cylinder rim**, where the ball's path is a circle and its envelope a torus:
//!   the plane's rim moves in by the radius, the cylinder's rim moves back by it, and the quarter
//!   torus between them is the blend. A boss's rim and a hole's rim are the same arithmetic with the
//!   material on opposite sides, and which one it is is read from the edge itself, not assumed.
//!
//! Outside the closure, with its own sentence: a blend against a curved face other than a coaxial
//! cylinder at a rim, a face beside the blend that is not square to its edge, two blends that meet
//! at a vertex without a corner patch, a three-edge corner whose faces are not square to one
//! another or that has a concave edge in it, a setback or radius longer than the faces it would
//! trim, and a **convex** blend that would end in the middle of a face — where the material carries
//! on past the corner the edge runs into and the blend needs a patch there that this build does not
//! state. A concave blend is the other case: it grows the face it ends against, so its
//! cross-section stands off that face and the corner it leaves is a real one.
//!
//! Orientation: a blend rewrites every loop it touches, and it states them all counter-clockwise
//! seen from outside their face. Which way a body's loops run is not part of its contract — a
//! validated loop is a chain, and the divergence integrals over a plane, a cylinder and a torus do
//! not read the winding at all — but over a **spherical** patch the winding *is* the sign of
//! `∫ n dA`, so one rule is stated for the whole body rather than inherited face by face.
//!
//! Identity: every new entity is minted by a [`cadio_model::Builder`] continuing the body's own ids,
//! so the same body blended twice produces the same ids (K0), and the journal the result carries
//! says what was created and what was deleted. A blend deletes the edges it replaces and the
//! vertices its trims retire; it shortens the edges it keeps, under their own identities.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;

use cadio_model::{
    Body, BodyIndex, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face,
    Loop, NurbsSurface, Point2, Point3, Sense, Shell, SolidBoundary, SurfaceDef, SurfaceRef,
    Tolerance, TopologyChange, TopologyJournal, Vector3, Vertex,
};

use crate::capability::Capability;
use crate::error::KernelError;

mod chain;
mod chain_faces;
mod clearance;
mod conics;
mod corners;
mod end_caps;
mod face_pair;
mod imported_fillet;
mod miter;
mod overflow;
mod parting;
mod patches;
mod periodic;
mod plan;
mod rails;
mod ribbon;
mod rims;
mod rolling_ball;
mod ruled;
mod setback;
mod sew;
mod stitch;
mod trim;
mod tritangent;
mod variable;

use chain::blend_tangent_variable_chain_with_continuity;
use chain_faces::{ChainFaces, relimit_chain_faces};
use conics::{ellipse_rim, sphere_plane_rim};
use corners::{
    Frame, corner_n_sided_of, corner_of, curve_is_straight, frame_of, one_cross_section, solve3,
    solve4, terminal,
};
use end_caps::{build_setback_leg_split, build_triangular_setback_cap_face};
pub use face_pair::BlendIntentReport;
use face_pair::{
    face_to_face_rolling_ball_with_report, pick_relimit_subface, point_distance_to_curve,
    shared_edge_face_pair_with_report,
};
use miter::{blend_two_edge_miter_variable, blend_variable_corner_component};
use overflow::tangent_away;
pub use overflow::{fillet_edges_with_overflow, propagate_tangent_chain};
use patches::{
    Loose, adaptive_spine_samples, arc_between, coons_patch_surface_4, cyclic,
    cylinder_curve_between, ellipse_cross_between, eval_oriented_curve, exact_cylinder_nurbs_patch,
    extrapolate_surface_if_low_span, fit_uniform_cubic, g1_hermite_coons_patch, line_between,
    uniform_cubic_knots,
};
use periodic::split_periodic_face;
use plan::{
    Corner, Knot, Model, Plan, TangentCap, cross_in_frame, inside_face, inward_of, model, plan_of,
    trim_point,
};
use rails::{
    build_g2_ribbon_nurbs, edge_between, ensure_face_pcurves, eval_surface_for_edge, flip_pcurve,
    make_cross_section_curve, outward_normal_at, point_inside_face_uv, rolling_ball_nurbs_blend,
    rolling_ball_nurbs_blend_law, unseam_nurbs_face,
};
use ribbon::{
    RibbonSolved, blend_connected_variable_component_with_continuity,
    build_ribbon_from_samples_with_continuity, solve_ribbon_data,
    solve_ribbon_data_with_continuity,
};
use rims::{rims, split_tangent_seam_faces};
use rolling_ball::{AnalyticCyl, PartedRibbon, part_ribbon, try_analytic_cyl_end_arcs};
use ruled::{Cutter, Piece, PieceUse, Sink, loop_domain, ruled, wind_outward};
pub use setback::VertexEdgeSetback;
use setback::{finalize_blend_body, vertex_setback_blend, vertex_setback_blend_per_edge};
use stitch::rolling_ball_nurbs_blend_law_with_continuity;
pub use tritangent::fillet_tritangent;
use variable::{
    SegmentedLaw, constant_chordal_radius_for_edge, edge_length, edge_tangent_at,
    multi_ribbon_blend, multi_ribbon_blend_with_continuity,
    multi_ribbon_components_with_continuity, validate_unique_edges,
};

/// What a blend produced: the body it built, and the history of the identities it minted.
#[derive(Debug, Clone, PartialEq)]
pub struct BlendResult {
    pub body: Body,
    pub journal: TopologyJournal,
}

/// Alias for [`BlendResult`] used by face-to-face and edge blend callers.
pub type EdgeBlendResult = BlendResult;

/// How far a blend cuts back, and where its surface comes from.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// A plane `distance` from the edge along each face.
    Chamfer(f64),
    /// An asymmetric chamfer: `d1` along `face_a` (if given, else `sides[0]`), `d2` along the other face.
    ChamferAsymmetric {
        face_a: Option<EntityId>,
        d1: f64,
        d2: f64,
    },
    /// A distance-angle chamfer: `distance` along `face_a` (if given, else `sides[0]`), tilted by `angle_rad`.
    ChamferDistanceAngle {
        face_a: Option<EntityId>,
        distance: f64,
        angle_rad: f64,
    },
    /// A cylinder of `radius` tangent to both faces.
    Fillet(f64),
}

impl Shape {
    fn size(self) -> f64 {
        match self {
            Shape::Chamfer(distance) => distance,
            Shape::ChamferAsymmetric { d1, d2, .. } => d1.min(d2),
            Shape::ChamferDistanceAngle { distance, .. } => distance,
            Shape::Fillet(radius) => radius,
        }
    }

    fn is_chamfer(self) -> bool {
        matches!(
            self,
            Shape::Chamfer(_)
                | Shape::ChamferAsymmetric { .. }
                | Shape::ChamferDistanceAngle { .. }
        )
    }
}

/// Chamfer the named edges by `distance`, measured along each adjacent face from the edge.
///
/// The faces beside every edge must be planes meeting it squarely, and every end of every edge must
/// be a three-face corner, one half of a chain, or one edge of a three-edge corner; anything else is
/// refused by name. The blend face is a plane, its two trim lines are exact, and the body it returns
/// passes [`crate::validate::validate`].
#[tracing::instrument(level = "debug", skip_all)]
pub fn chamfer_edges(
    body: &Body,
    edges: &[EntityId],
    distance: f64,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    blend(body, edges, Shape::Chamfer(distance), tolerance)
}

/// Chamfer the named edges asymmetrically with setback `d1` along `face_a` and `d2` along the
/// adjacent face.
pub fn chamfer_edges_asymmetric(
    body: &Body,
    edges: &[EntityId],
    face_a: EntityId,
    d1: f64,
    d2: f64,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    if !(d1.is_finite() && d1 > 0.0 && d2.is_finite() && d2 > 0.0) {
        return Err(KernelError::Degenerate {
            what: "an asymmetric chamfer needs positive, finite distances d1 and d2",
        });
    }
    blend(
        body,
        edges,
        Shape::ChamferAsymmetric {
            face_a: Some(face_a),
            d1,
            d2,
        },
        tolerance,
    )
}

/// Chamfer the named edges with setback `distance` along `face_a` and angle `angle_rad` from `face_a`.
///
/// For dihedral interior angle `phi` between the two faces, the setback on the second face is
/// `d2 = distance * sin(angle_rad) / sin(pi - phi - angle_rad)`.
pub fn chamfer_edges_distance_angle(
    body: &Body,
    edges: &[EntityId],
    face_a: EntityId,
    distance: f64,
    angle_rad: f64,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    if !(distance.is_finite() && distance > 0.0) {
        return Err(KernelError::Degenerate {
            what: "a distance-angle chamfer needs a positive, finite distance",
        });
    }
    if !(angle_rad.is_finite() && angle_rad > 0.0 && angle_rad < std::f64::consts::PI) {
        return Err(KernelError::Degenerate {
            what: "a distance-angle chamfer needs an angle in (0, pi) radians",
        });
    }
    blend(
        body,
        edges,
        Shape::ChamferDistanceAngle {
            face_a: Some(face_a),
            distance,
            angle_rad,
        },
        tolerance,
    )
}

/// Fillet the named edges at `radius`: the surface a ball of that radius sweeps as it rolls along
/// the edge tangent to both faces. Straight edges between planes, chains, three-edge corners, and
/// circular plane–cylinder rims are inside the closure; the rest is refused by name.
#[tracing::instrument(level = "debug", skip_all)]
pub fn fillet_edges(
    body: &Body,
    edges: &[EntityId],
    radius: f64,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    blend(body, edges, Shape::Fillet(radius), tolerance)
}

/// Fillet between two faces (`face_a` and `face_b`) at `radius`.
pub fn fillet_faces(
    body: &Body,
    face_a: EntityId,
    face_b: EntityId,
    radius: f64,
    tolerance: Tolerance,
) -> Result<EdgeBlendResult, KernelError> {
    fillet_face_to_face(body, face_a, face_b, radius, tolerance)
}

/// Face-to-face rolling-ball fillet closure between `face_a` and `face_b` at `radius`.
/// Delegates shared-edge pairs to [`fillet_edges`] with strict intent checks; solves
/// offset-surface intersection for chamfer/bridge faces and refuses unsupported configurations
/// via `KernelError::unsupported` without silently shrinking `radius`.
#[tracing::instrument(level = "debug", skip_all)]
pub fn fillet_face_to_face(
    body: &Body,
    face_a: EntityId,
    face_b: EntityId,
    radius: f64,
    tolerance: Tolerance,
) -> Result<EdgeBlendResult, KernelError> {
    fillet_face_to_face_with_report(body, face_a, face_b, radius, tolerance).map(|(res, _)| res)
}

/// Face-to-face rolling-ball fillet closure returning both the validated solid and structured
/// [`BlendIntentReport`] (strict radius bounds, G1 rail tangency, and signed rib contact land).
#[tracing::instrument(level = "debug", skip_all)]
pub fn fillet_face_to_face_with_report(
    body: &Body,
    face_a: EntityId,
    face_b: EntityId,
    radius: f64,
    tolerance: Tolerance,
) -> Result<(EdgeBlendResult, BlendIntentReport), KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(refuse(
            "a blend rebuilds the closed boundary of a solid, and this body is not one",
        ));
    }
    if !(radius.is_finite() && radius > 0.0) {
        return Err(KernelError::Degenerate {
            what: "a blend needs a positive, finite distance or radius",
        });
    }
    if face_a == face_b {
        return Err(KernelError::Degenerate {
            what: "a face-to-face blend needs two distinct faces",
        });
    }
    if find_face(body, face_a).is_none() || find_face(body, face_b).is_none() {
        return Err(KernelError::Degenerate {
            what: "a face-to-face blend names a face this body does not have",
        });
    }
    let index = body.index();
    let shared: Vec<EntityId> = body
        .edges
        .iter()
        .filter(|edge| {
            let faces = index.faces_of_edge(edge.id);
            faces.contains(&face_a) && faces.contains(&face_b)
        })
        .map(|edge| edge.id)
        .collect();
    if !shared.is_empty() {
        return shared_edge_face_pair_with_report(body, face_a, face_b, &shared, radius, tolerance);
    }
    face_to_face_rolling_ball_with_report(body, face_a, face_b, radius, tolerance)
}

/// A radius law `r(s)` parameterized by normalized edge parameter `s in [0, 1]`.
#[derive(Debug, Clone, PartialEq)]
pub enum RadiusLaw {
    /// Constant radius along the entire edge.
    Constant(f64),
    /// Linearly varying radius from `start` at `s = 0` to `end` at `s = 1`.
    Linear { start: f64, end: f64 },
    /// Smooth cubic Hermite (`3s^2 - 2s^3`) transition from `start` at `s = 0` to `end` at `s = 1`.
    Smooth { start: f64, end: f64 },
    /// Piecewise-linear table of `(s_i, r_i)` pairs sorted by `s_i in [0, 1]`.
    Table(Vec<(f64, f64)>),
}

impl RadiusLaw {
    /// Evaluate the radius at normalized parameter `s in [0, 1]`.
    pub fn eval(&self, s: f64) -> f64 {
        let t = s.clamp(0.0, 1.0);
        match self {
            RadiusLaw::Constant(r) => *r,
            RadiusLaw::Linear { start, end } => start + (end - start) * t,
            RadiusLaw::Smooth { start, end } => {
                let h = t * t * (3.0 - 2.0 * t);
                start + (end - start) * h
            }
            RadiusLaw::Table(pts) => {
                if pts.is_empty() {
                    return 0.0;
                }
                if t <= pts[0].0 {
                    return pts[0].1;
                }
                for w in pts.windows(2) {
                    let (s0, r0) = w[0];
                    let (s1, r1) = w[1];
                    if t <= s1 && (s1 - s0).abs() > 1e-12 {
                        let frac = (t - s0) / (s1 - s0);
                        return r0 + (r1 - r0) * frac;
                    }
                }
                pts.last().map_or(0.0, |p| p.1)
            }
        }
    }

    fn representative(&self) -> f64 {
        self.eval(0.5)
    }

    fn validate(&self) -> Result<(), KernelError> {
        let check = |r: f64| r.is_finite() && r > 0.0;
        let ok = match self {
            RadiusLaw::Constant(r) => check(*r),
            RadiusLaw::Linear { start, end } | RadiusLaw::Smooth { start, end } => {
                check(*start) && check(*end)
            }
            RadiusLaw::Table(pts) => {
                !pts.is_empty() && pts.iter().all(|(s, r)| s.is_finite() && check(*r))
            }
        };
        if !ok {
            return Err(KernelError::Degenerate {
                what: "a variable-radius fillet needs positive, finite radii along the law",
            });
        }
        Ok(())
    }
}

/// Fillet one or more edges (straight or curved: `Line`, `Arc`, `Circle`, `Nurbs`) using a
/// variable [`RadiusLaw`] via rolling-ball station solving and NURBS ribbon skinning.
///
/// Handles single edges, disjoint multi-edge selections, tangent/angled chains, and `N >= 3`
/// corners whose incident edges converge to a common corner radius.
pub fn fillet_edges_variable(
    body: &Body,
    edges: &[EntityId],
    law: RadiusLaw,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(refuse(
            "a blend rebuilds the closed boundary of a solid, and this body is not one",
        ));
    }
    law.validate()?;
    let unique_edges = validate_unique_edges(body, edges)?;
    let stated = stated(body, tolerance);
    if unique_edges.len() == 1 {
        return rolling_ball_nurbs_blend_law(body, unique_edges[0], &law, None, stated);
    }
    multi_ribbon_blend(body, &unique_edges, &law, None, stated)
}

/// Fillet one or more edges with constant chordal width `w = ||R_a(s, r) - R_b(s, r)||` between
/// the two contact rails, solving `r(s)` at each station from initial guess
/// `r = w / (2 * sin((pi - alpha) / 2))` and feeding constant/multi-ribbon blending pipelines.
pub fn fillet_edges_chordal(
    body: &Body,
    edges: &[EntityId],
    chord_width: f64,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(refuse(
            "a blend rebuilds the closed boundary of a solid, and this body is not one",
        ));
    }
    if !(chord_width.is_finite() && chord_width > 0.0) {
        return Err(KernelError::Degenerate {
            what: "a chordal-width fillet needs a positive, finite chord width",
        });
    }
    let unique_edges = validate_unique_edges(body, edges)?;
    let stated = stated(body, tolerance);
    if unique_edges.len() == 1 {
        let approx = RadiusLaw::Constant(chord_width * 0.75);
        return rolling_ball_nurbs_blend_law(
            body,
            unique_edges[0],
            &approx,
            Some(chord_width),
            stated,
        );
    }
    let approx = RadiusLaw::Constant(chord_width * 0.75);
    multi_ribbon_blend(body, &unique_edges, &approx, Some(chord_width), stated)
}

/// Cross-section continuity mode for rolling-ball edge blends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BlendContinuity {
    /// Standard circular-arc cross-section (`G1` tangent-continuous to both support faces).
    G1Circular,
    /// Degree-5 curvature-continuous cross-section (`G2` tangent- and curvature-continuous to both support faces).
    G2Curvature,
    /// Rational quadratic conic cross-section with shape parameter `rho` in `(0, 1)`:
    /// `rho = 0.5` is parabolic, `rho < 0.5` elliptical, and `rho > 0.5` hyperbolic.
    Conic { rho: f64 },
}

impl BlendContinuity {
    /// Validate that a conic shape parameter lies strictly inside `(0, 1)`.
    pub(crate) fn validate(self) -> Result<(), KernelError> {
        if let BlendContinuity::Conic { rho } = self
            && !(rho.is_finite() && rho > 0.0 && rho < 1.0)
        {
            return Err(KernelError::Degenerate {
                what: "a conic blend needs a finite shape parameter rho strictly between 0 and 1",
            });
        }
        Ok(())
    }

    /// Middle control-point weight for the cross-section; `circular` is the circular-arc weight.
    pub(super) fn middle_weight(self, circular: f64) -> f64 {
        match self {
            BlendContinuity::Conic { rho } => rho / (1.0 - rho),
            _ => circular,
        }
    }
}

/// Fillet the named edges at constant `radius` with `G2` curvature-continuous cross-sections.
pub fn fillet_edges_g2(
    body: &Body,
    edges: &[EntityId],
    radius: f64,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    if !(radius.is_finite() && radius > 0.0) {
        return Err(KernelError::Degenerate {
            what: "a blend needs a positive, finite distance or radius",
        });
    }
    fillet_edges_variable_with_continuity(
        body,
        edges,
        RadiusLaw::Constant(radius),
        BlendContinuity::G2Curvature,
        tolerance,
    )
}

/// Fillet the named edges at constant `radius` with explicit [`BlendContinuity`].
pub fn fillet_edges_with_continuity(
    body: &Body,
    edges: &[EntityId],
    radius: f64,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    if !(radius.is_finite() && radius > 0.0) {
        return Err(KernelError::Degenerate {
            what: "a blend needs a positive, finite distance or radius",
        });
    }
    continuity.validate()?;
    if continuity == BlendContinuity::G1Circular {
        return fillet_edges(body, edges, radius, tolerance);
    }
    fillet_edges_variable_with_continuity(
        body,
        edges,
        RadiusLaw::Constant(radius),
        continuity,
        tolerance,
    )
}

/// Fillet one or more edges using a variable [`RadiusLaw`] and explicit [`BlendContinuity`].
pub fn fillet_edges_variable_with_continuity(
    body: &Body,
    edges: &[EntityId],
    law: RadiusLaw,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    continuity.validate()?;
    if continuity == BlendContinuity::G1Circular {
        return fillet_edges_variable(body, edges, law, tolerance);
    }
    if body.kind != BodyKind::Solid {
        return Err(refuse(
            "a blend rebuilds the closed boundary of a solid, and this body is not one",
        ));
    }
    law.validate()?;
    let unique_edges = validate_unique_edges(body, edges)?;
    let stated = stated(body, tolerance);
    if unique_edges.len() == 1 {
        return rolling_ball_nurbs_blend_law_with_continuity(
            body,
            unique_edges[0],
            &law,
            None,
            continuity,
            stated,
        );
    }
    multi_ribbon_blend_with_continuity(body, &unique_edges, &law, None, continuity, stated)
}

/// Fillet all `N >= 3` edges converging at `vertex` with uniform `radius` and `setback` (`> radius`),
/// trimming each ribbon back by `setback` from `vertex` and closing the `2N`-edge setback loop with
/// G1-continuous biquartic NURBS corner patches across convex, concave, or mixed-valence corners.
pub fn fillet_vertex_setback(
    body: &Body,
    vertex: EntityId,
    radius: f64,
    setback: f64,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(refuse(
            "a blend rebuilds the closed boundary of a solid, and this body is not one",
        ));
    }
    if !(radius.is_finite() && radius > 0.0 && setback.is_finite() && setback > 0.0) {
        return Err(KernelError::Degenerate {
            what: "a vertex setback blend needs positive, finite radius and setback",
        });
    }
    let tol = stated(body, tolerance);
    vertex_setback_blend(body, vertex, radius, setback, tol)
}

/// Fillet all `N >= 3` edges converging at `vertex` with explicit per-edge radii and setbacks
/// (`setback > radius` for every incident edge), supporting asymmetric setbacks and mixed
/// convex/concave edge valences with G1 corner continuity.
pub fn fillet_vertex_setback_per_edge(
    body: &Body,
    vertex: EntityId,
    specs: &[VertexEdgeSetback],
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(refuse(
            "a blend rebuilds the closed boundary of a solid, and this body is not one",
        ));
    }
    if specs.len() < 3 {
        return Err(refuse(
            "a per-edge vertex setback blend requires at least 3 incident edge specifications",
        ));
    }
    let tol = stated(body, tolerance);
    vertex_setback_blend_per_edge(body, vertex, specs, tol)
}

/// How a blend behaves when it encounters a keep-edge or overflows a support face.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverflowMode {
    /// Trim the blend ribbon at the parting curve against the keep-edge's adjacent face (Season I).
    TrimAtKeepEdge,
    /// Roll the blend across the keep-edge onto the adjacent face as a multi-face ribbon (Season II).
    RollOverKeepEdge,
}

fn blend(
    body: &Body,
    edges: &[EntityId],
    shape: Shape,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(refuse(
            "a blend rebuilds the closed boundary of a solid, and this body is not one",
        ));
    }
    let size = shape.size();
    if !(size.is_finite() && size > 0.0) {
        return Err(KernelError::Degenerate {
            what: "a blend needs a positive, finite distance or radius",
        });
    }
    if edges.is_empty() {
        return Err(KernelError::Degenerate {
            what: "a blend names no edge",
        });
    }
    let stated = stated(body, tolerance);
    let normalized = imported_fillet::normalize_imported_for_blend(body, edges, stated);
    let body = &normalized;
    let index = body.index();
    let is_analytic_rim_pair = |id: EntityId| -> bool {
        if !imported_fillet::is_closed_circular_rim(body, id) {
            return false;
        }
        let faces = index.faces_of_edge(id);
        if faces.len() != 2 {
            return false;
        }
        let s0 = find_face(body, faces[0]).and_then(|f| body.surface(f.surface));
        let s1 = find_face(body, faces[1]).and_then(|f| body.surface(f.surface));
        matches!(
            (s0, s1),
            (
                Some(SurfaceDef::Plane { .. }),
                Some(SurfaceDef::Cylinder { .. } | SurfaceDef::Sphere { .. })
            ) | (
                Some(SurfaceDef::Cylinder { .. } | SurfaceDef::Sphere { .. }),
                Some(SurfaceDef::Plane { .. })
            )
        )
    };
    let is_planar_straight = |id: EntityId| -> bool {
        let is_line = body
            .edge(id)
            .and_then(|e| body.curve(e.curve))
            .is_some_and(|c| matches!(c, CurveDef::Line { .. }));
        if !is_line {
            return false;
        }
        let faces = index.faces_of_edge(id);
        faces.len() == 2
            && faces.iter().all(|&fid| {
                find_face(body, fid)
                    .and_then(|f| body.surface(f.surface))
                    .is_some_and(|s| matches!(s, SurfaceDef::Plane { .. }))
            })
    };
    let circular = edges
        .iter()
        .filter(|id| {
            matches!(
                body.edge(**id).and_then(|edge| body.curve(edge.curve)),
                Some(CurveDef::Circle { .. } | CurveDef::Ellipse { .. })
            )
        })
        .count();
    if circular > 0 {
        if circular != edges.len() {
            if let Shape::Fillet(radius) = shape {
                let unique = validate_unique_edges(body, edges)?;
                return multi_ribbon_components_with_continuity(
                    body,
                    &unique,
                    &RadiusLaw::Constant(radius),
                    None,
                    BlendContinuity::G1Circular,
                    stated,
                );
            }
            return Err(refuse(
                "one request blends either circular/elliptical rims or straight edges, not both: \
                 the two are different surgeries",
            ));
        }
        if edges.len() == 1
            && let Shape::Fillet(radius) = shape
            && !is_analytic_rim_pair(edges[0])
        {
            return rolling_ball_nurbs_blend(body, edges[0], radius, stated);
        }
        if edges.len() >= 2
            && let Shape::Fillet(radius) = shape
            && !edges.iter().all(|&id| is_analytic_rim_pair(id))
        {
            let unique = validate_unique_edges(body, edges)?;
            return multi_ribbon_components_with_continuity(
                body,
                &unique,
                &RadiusLaw::Constant(radius),
                None,
                BlendContinuity::G1Circular,
                stated,
            );
        }
        return rims(body, edges, shape, stated);
    }
    if edges.len() == 1 {
        let id = edges[0];
        let is_nurbs_edge = body
            .edge(id)
            .and_then(|e| body.curve(e.curve))
            .is_some_and(|c| matches!(c, CurveDef::Nurbs(_)));
        let faces = index.faces_of_edge(id);
        let has_curved_face = faces.len() == 2
            && faces[0] != faces[1]
            && faces.iter().any(|&fid| {
                find_face(body, fid)
                    .and_then(|f| body.surface(f.surface))
                    .is_some_and(|s| !matches!(s, SurfaceDef::Plane { .. }))
            });
        if (is_nurbs_edge && faces.len() == 2 && faces[0] != faces[1]) || has_curved_face {
            return match shape {
                Shape::Fillet(radius) => rolling_ball_nurbs_blend(body, id, radius, stated),
                Shape::Chamfer(_)
                | Shape::ChamferAsymmetric { .. }
                | Shape::ChamferDistanceAngle { .. } => Err(refuse(format!(
                    "chamfer along curved Edge({}) or curved support face is outside this closure",
                    id.value()
                ))),
            };
        }
    } else if let Shape::Fillet(radius) = shape
        && !edges.iter().all(|&id| is_planar_straight(id))
    {
        let unique = validate_unique_edges(body, edges)?;
        return multi_ribbon_components_with_continuity(
            body,
            &unique,
            &RadiusLaw::Constant(radius),
            None,
            BlendContinuity::G1Circular,
            stated,
        );
    }
    let mut plans: Vec<Plan> = Vec::new();
    for &id in edges {
        if plans.iter().any(|plan| plan.edge == id) {
            continue;
        }
        plans.push(plan_of(body, &index, id, shape, stated)?);
    }
    ruled(body, &index, &plans, shape, stated)
}

/// A tolerance every new entity may state: the caller's and the body's own modeling tolerance,
/// without letting an unrelated coarse face elsewhere in an imported solid loosen the whole
/// operation. Local `tol(vertex) >= tol(edge) >= tol(face)` ordering on touched entities is
/// enforced separately by [`grade_blend_tolerance_order`].
fn stated(body: &Body, tolerance: Tolerance) -> Tolerance {
    let mut linear = tolerance.linear().max(body.tolerance.linear());
    let mut angular = tolerance.angular().max(body.tolerance.angular());
    let mut resolution = tolerance.resolution().max(body.tolerance.resolution());
    if !linear.is_finite() || linear <= 0.0 {
        linear = 1e-7;
    }
    if !angular.is_finite() || angular <= 0.0 {
        angular = 1e-9;
    }
    if !resolution.is_finite() || resolution <= 0.0 {
        resolution = 1e-4;
    }
    Tolerance::stated(linear, angular, resolution).unwrap_or(tolerance)
}

/// Locally enforce `tol(vertex) >= tol(edge) >= tol(face)` on entities created or reconnected by
/// a blend without altering `Body::tolerance` or untouched faces elsewhere in the solid.
pub(super) fn grade_blend_tolerance_order(body: &mut Body, journal: &TopologyJournal) {
    let created: BTreeSet<u64> = journal
        .changes()
        .iter()
        .filter_map(|change| match change {
            TopologyChange::Created { id } => Some(id.value()),
            _ => None,
        })
        .collect();
    if created.is_empty() {
        return;
    }
    let touched_edges: BTreeSet<u64> = body
        .edges
        .iter()
        .filter(|edge| {
            created.contains(&edge.id.value())
                || edge.vertices.iter().any(|v| created.contains(&v.value()))
        })
        .map(|edge| edge.id.value())
        .collect();
    let mut edge_min: BTreeMap<u64, f64> = BTreeMap::new();
    for shell in &body.shells {
        for face in &shell.faces {
            let face_created = created.contains(&face.id.value());
            let f_lin = face.tolerance.linear();
            for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
                let eid = coedge.edge.value();
                if face_created || touched_edges.contains(&eid) {
                    edge_min
                        .entry(eid)
                        .and_modify(|cur| *cur = cur.max(f_lin))
                        .or_insert(f_lin);
                }
            }
        }
    }
    let mut vert_min: BTreeMap<u64, f64> = BTreeMap::new();
    for edge in &mut body.edges {
        let eid = edge.id.value();
        let mut raised = false;
        if let Some(&need) = edge_min.get(&eid)
            && need > edge.tolerance.linear()
        {
            edge.tolerance.widen_linear(need);
            raised = true;
        }
        let e_lin = edge.tolerance.linear();
        if raised || touched_edges.contains(&eid) {
            for vid in edge.vertices {
                vert_min
                    .entry(vid.value())
                    .and_modify(|cur| *cur = cur.max(e_lin))
                    .or_insert(e_lin);
            }
        }
    }
    for vertex in &mut body.vertices {
        if let Some(&need) = vert_min.get(&vertex.id.value())
            && need > vertex.tolerance.linear()
        {
            vertex.tolerance.widen_linear(need);
        }
    }
}

fn refuse(reason: impl Into<std::borrow::Cow<'static, str>>) -> KernelError {
    KernelError::unsupported(Capability::FilletFourEdges, reason)
}

fn find_face(body: &Body, id: EntityId) -> Option<&Face> {
    body.shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .find(|face| face.id == id)
}

fn directed(edge: &Edge, sense: Sense) -> (EntityId, EntityId) {
    match sense {
        Sense::Forward => (edge.vertices[0], edge.vertices[1]),
        Sense::Reversed => (edge.vertices[1], edge.vertices[0]),
    }
}

/// A one-to-one rebuild preserves identities, but it cannot by itself
/// prove that an enclosed shell still lies strictly inside its owner.
fn rebuilt_shells(body: &Body, occupants: Vec<Vec<Face>>) -> Result<Vec<Shell>, KernelError> {
    if clearance::needs_proof(body) {
        return Err(refuse("cannot certify cavity clearance for this blend"));
    }
    shells_after_clearance(body, occupants)
}

fn shells_after_clearance(
    body: &Body,
    occupants: Vec<Vec<Face>>,
) -> Result<Vec<Shell>, KernelError> {
    if occupants.len() != body.shells.len() {
        return Err(refuse("a blend must preserve the input shells"));
    }
    Ok(body
        .shells
        .iter()
        .zip(occupants)
        .map(|(shell, faces)| Shell {
            faces,
            boundary: shell.boundary,
        })
        .collect())
}

/// Solid owners share the ID space used for newly created topology.
fn first_free_id(body: &Body) -> u64 {
    let mut next = body.id.value() + 1;
    for vertex in &body.vertices {
        next = next.max(vertex.id.value() + 1);
    }
    for edge in &body.edges {
        next = next.max(edge.id.value() + 1);
    }
    for shell in &body.shells {
        if let Some(SolidBoundary::Outer(owner) | SolidBoundary::Void(owner)) = shell.boundary {
            next = next.max(owner.value() + 1);
        }
        for face in &shell.faces {
            next = next.max(face.id.value() + 1);
        }
    }
    next
}
