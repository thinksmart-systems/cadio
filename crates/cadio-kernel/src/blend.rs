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
    Loop, NurbsSurface, Point2, Point3, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance,
    TopologyChange, TopologyJournal, Vector3, Vertex,
};

use crate::capability::Capability;
use crate::error::KernelError;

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
/// the edge tangent to both faces.
///
/// A convex edge loses material and a concave one gains it, and both are the same arithmetic with
/// the ball's centre on opposite sides of the faces. Straight edges between planes, chains,
/// three-edge corners and a circular plane–cylinder rim are inside the closure; the rest is refused
/// by name rather than approximated.
pub fn fillet_edges(
    body: &Body,
    edges: &[EntityId],
    radius: f64,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    blend(body, edges, Shape::Fillet(radius), tolerance)
}

/// Fillet between two faces (`face_a` and `face_b`) at `radius`.
///
/// Delegates to [`fillet_face_to_face`] so both shared-edge pairs and face-to-face
/// rolling-ball bridge topologies are handled uniformly.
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
///
/// When `face_a` and `face_b` share sharp edge(s), delegates to [`fillet_edges`].
/// When they are separated by a chamfer or bridge face, solves the rolling-ball center spine via
/// surface–surface intersection of signed offset surfaces, trims `face_a` and `face_b` along the
/// contact rails, retires the bridge face, and closes the solid watertightly. Disjoint, parallel,
/// or unsupported multi-face configurations are explicitly refused via `KernelError::unsupported`.
pub fn fillet_face_to_face(
    body: &Body,
    face_a: EntityId,
    face_b: EntityId,
    radius: f64,
    tolerance: Tolerance,
) -> Result<EdgeBlendResult, KernelError> {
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
        return fillet_edges(body, &shared, radius, tolerance);
    }
    face_to_face_rolling_ball(body, face_a, face_b, radius, tolerance)
}

/// Signed rolling-ball offset surface along `material_sign * radius` from `face`'s outward normal.
fn offset_surface_for_ball(
    surf: &SurfaceDef,
    face_sense: Sense,
    material_sign: f64,
    radius: f64,
    tolerance: Tolerance,
) -> Option<SurfaceDef> {
    let sense_sign = match face_sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    let signed_d = material_sign * sense_sign * radius;
    match surf {
        SurfaceDef::Plane { origin, normal } => {
            let n = normal.normalized()?;
            Some(SurfaceDef::Plane {
                origin: *origin + n * signed_d,
                normal: n,
            })
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius: r,
        } => {
            let r_new = *r + signed_d;
            (r_new.is_finite() && r_new > tolerance.linear * 4.0).then_some(SurfaceDef::Cylinder {
                origin: *origin,
                axis: *axis,
                radius: r_new,
            })
        }
        SurfaceDef::Sphere { centre, radius: r } => {
            let r_new = *r + signed_d;
            (r_new.is_finite() && r_new > tolerance.linear * 4.0).then_some(SurfaceDef::Sphere {
                centre: *centre,
                radius: r_new,
            })
        }
        other => Some(SurfaceDef::Offset {
            base: Box::new(other.clone()),
            distance: signed_d,
        }),
    }
}

/// Closest Euclidean distance from `pt` to `curve` via coarse sampling plus ternary refinement.
fn point_distance_to_curve(curve: &CurveDef, pt: Point3) -> f64 {
    let mut best_k = 0usize;
    let mut best_d = f64::INFINITY;
    for k in 0..=64 {
        let d = curve.point_at(k as f64 / 64.0).distance(pt);
        if d < best_d {
            best_d = d;
            best_k = k;
        }
    }
    let mut lo = (best_k.saturating_sub(1) as f64) / 64.0;
    let mut hi = ((best_k + 1).min(64) as f64) / 64.0;
    for _ in 0..40 {
        let m1 = lo + (hi - lo) / 3.0;
        let m2 = hi - (hi - lo) / 3.0;
        if curve.point_at(m1).distance(pt) <= curve.point_at(m2).distance(pt) {
            hi = m2;
        } else {
            lo = m1;
        }
    }
    curve.point_at(0.5 * (lo + hi)).distance(pt)
}

/// Select the kept subface from a parting split by rejecting pieces that still border `old_curve`.
fn pick_relimit_subface(
    res: &crate::face_split::FaceSplitResult,
    old_curve: Option<&CurveDef>,
    fallback_mid: Point3,
    linear_tol: f64,
) -> Option<Face> {
    let mut best: Option<((bool, f64, f64), Face)> = None;
    for fid in &res.face_ids {
        let Some(f) = find_face(&res.sheet, *fid) else {
            continue;
        };
        let mut has_old_edge = false;
        let mut min_curve_dist = f64::INFINITY;
        let mut max_v_dist = 0.0_f64;
        for l in &f.loops {
            for c in &l.coedges {
                if let Some(e) = res.sheet.edge(c.edge) {
                    if let Some(ec) = res.sheet.curve(e.curve) {
                        if let Some(old_c) = old_curve
                            && point_distance_to_curve(old_c, ec.point_at(0.5)) <= linear_tol * 32.0
                        {
                            has_old_edge = true;
                        }
                        for s in [0.25, 0.5, 0.75] {
                            min_curve_dist =
                                min_curve_dist.min(ec.point_at(s).distance(fallback_mid));
                        }
                    }
                    for vid in e.vertices {
                        if let Some(v) = res.sheet.vertex(vid) {
                            max_v_dist = max_v_dist.max(v.point.distance(fallback_mid));
                        }
                    }
                }
            }
        }
        let key = (!has_old_edge, min_curve_dist, max_v_dist);
        if best.as_ref().is_none_or(|(b, _)| key > *b) {
            best = Some((key, f.clone()));
        }
    }
    best.map(|(_, f)| f)
}

fn face_to_face_rolling_ball(
    body: &Body,
    face_a_id: EntityId,
    face_b_id: EntityId,
    radius: f64,
    tolerance: Tolerance,
) -> Result<EdgeBlendResult, KernelError> {
    use crate::surface_eval::SurfaceEval;

    let tol = stated(body, tolerance);
    let fa = find_face(body, face_a_id).ok_or(KernelError::Degenerate {
        what: "face_a missing in face_to_face_rolling_ball",
    })?;
    let fb = find_face(body, face_b_id).ok_or(KernelError::Degenerate {
        what: "face_b missing in face_to_face_rolling_ball",
    })?;
    let surf_a = body
        .surface(fa.surface)
        .ok_or(KernelError::Degenerate {
            what: "face_a states no surface",
        })?
        .clone();
    let surf_b = body
        .surface(fb.surface)
        .ok_or(KernelError::Degenerate {
            what: "face_b states no surface",
        })?
        .clone();

    let index = body.index();
    let bridge_faces: Vec<&Face> = body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| f.id != face_a_id && f.id != face_b_id)
        .filter(|f| {
            let mut touches_a = false;
            let mut touches_b = false;
            for c in f.loops.iter().flat_map(|l| &l.coedges) {
                let fs = index.faces_of_edge(c.edge);
                if fs.contains(&face_a_id) {
                    touches_a = true;
                }
                if fs.contains(&face_b_id) {
                    touches_b = true;
                }
            }
            touches_a && touches_b
        })
        .collect();
    let fc = if bridge_faces.len() == 1 {
        bridge_faces[0]
    } else if bridge_faces.len() <= 3 {
        let mut chosen: Option<&Face> = None;
        for &cand in &bridge_faces {
            let cand_edges: BTreeSet<u64> = cand
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .map(|c| c.edge.value())
                .collect();
            let touches_all_others = bridge_faces.iter().all(|&other| {
                other.id == cand.id
                    || other
                        .loops
                        .iter()
                        .flat_map(|l| &l.coedges)
                        .any(|c| cand_edges.contains(&c.edge.value()))
            });
            if !touches_all_others {
                continue;
            }
            let e_a_cnt = cand
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .filter(|c| index.faces_of_edge(c.edge).contains(&face_a_id))
                .count();
            let e_b_cnt = cand
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .filter(|c| index.faces_of_edge(c.edge).contains(&face_b_id))
                .count();
            if e_a_cnt == 1 && e_b_cnt == 1 {
                chosen = Some(cand);
                if bridge_faces.len() == 3 {
                    break;
                }
            }
        }
        chosen.ok_or_else(|| {
            refuse(
                "the two faces do not share an edge or a single rolling-ball bridge face to blend",
            )
        })?
    } else {
        return Err(refuse(
            "the two faces do not share an edge or a single rolling-ball bridge face to blend",
        ));
    };
    let fc_edges_a: Vec<EntityId> = fc
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge)
        .filter(|&eid| index.faces_of_edge(eid).contains(&face_a_id))
        .collect();
    let fc_edges_b: Vec<EntityId> = fc
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge)
        .filter(|&eid| index.faces_of_edge(eid).contains(&face_b_id))
        .collect();
    if fc_edges_a.len() != 1 || fc_edges_b.len() != 1 {
        return Err(refuse(
            "face-to-face rolling-ball blend requires one bridge edge per support face",
        ));
    }
    let e_ac_id = fc_edges_a[0];
    let e_bc_id = fc_edges_b[0];

    let ssi_domain = |face: &Face, surf: &SurfaceDef| -> Option<Domain> {
        let mut dom = parting::PartingContext::face_domain(body, face).or(face.domain)?;
        if matches!(surf, SurfaceDef::Plane { .. }) {
            dom = Domain::new(
                dom.u0 - radius,
                dom.u1 + radius,
                dom.v0 - radius,
                dom.v1 + radius,
            );
        }
        Some(dom)
    };
    let Some(dom_a) = ssi_domain(fa, &surf_a) else {
        return Err(refuse(
            "face_a lacks a bounded domain for rolling-ball intersection",
        ));
    };
    let Some(dom_b) = ssi_domain(fb, &surf_b) else {
        return Err(refuse(
            "face_b lacks a bounded domain for rolling-ball intersection",
        ));
    };

    let point_on_face = |face: &Face, surf: &SurfaceDef, pt: Point3, slack: f64| -> bool {
        if let Some(frame) = frame_of(body, face.id) {
            return inside_face(body, face.id, frame, pt, slack);
        }
        point_inside_face_uv(body, face, surf, pt, slack, tol)
    };

    struct SolvedSpine {
        sign: f64,
        closed: bool,
        centers: Vec<Point3>,
        qa_pts: Vec<Point3>,
        qb_pts: Vec<Point3>,
        n_a_mid: Vector3,
        n_b_mid: Vector3,
    }
    let mut solved: Option<SolvedSpine> = None;

    for sign in [-1.0_f64, 1.0_f64] {
        let (Some(off_a), Some(off_b)) = (
            offset_surface_for_ball(&surf_a, fa.sense, sign, radius, tol),
            offset_surface_for_ball(&surf_b, fb.sense, sign, radius, tol),
        ) else {
            continue;
        };
        let Ok(crate::ssi::SsiOutcome::Transverse { branches }) =
            crate::ssi::intersect_surfaces(&off_a, dom_a, &off_b, dom_b, tol)
        else {
            continue;
        };
        for branch in branches {
            let n_samples =
                adaptive_spine_samples(|t| branch.curve_3d.point_at(t), None, branch.closed, tol)
                    .max(16);
            let refine_station = |t: f64| -> Option<(Point3, Point3, Point3, Vector3, Vector3)> {
                let mut c = branch.curve_3d.point_at(t);
                let h = 1e-4;
                let tk = if branch.closed {
                    let tm = (t - h).rem_euclid(1.0);
                    let tp = (t + h).rem_euclid(1.0);
                    (branch.curve_3d.point_at(tp) - branch.curve_3d.point_at(tm)).normalized()
                } else {
                    (branch.curve_3d.point_at((t + h).min(1.0))
                        - branch.curve_3d.point_at((t - h).max(0.0)))
                    .normalized()
                }?;
                let c0 = c;
                for _ in 0..16 {
                    let pa = surf_a.closest_point(c, None, tol.linear * 0.01)?;
                    let pb = surf_b.closest_point(c, None, tol.linear * 0.01)?;
                    let na = outward_normal_at(&surf_a, fa.sense, pa.u, pa.v)?;
                    let nb = outward_normal_at(&surf_b, fb.sense, pb.u, pb.v)?;
                    let qa = pa.point;
                    let qb = pb.point;
                    let f0 = (c - qa).dot(na) - sign * radius;
                    let f1 = (c - qb).dot(nb) - sign * radius;
                    let f2 = (c - c0).dot(tk);
                    if f0.abs().max(f1.abs()).max(f2.abs()) <= tol.linear * 1e-2 {
                        return Some((c, qa, qb, na, nb));
                    }
                    let dc = solve3([
                        [na.x, na.y, na.z, -f0],
                        [nb.x, nb.y, nb.z, -f1],
                        [tk.x, tk.y, tk.z, -f2],
                    ])?;
                    c = c + Vector3::from(dc);
                }
                None
            };

            let mut t_start = 0.0;
            let mut t_end = 1.0;
            if !branch.closed {
                let probe_cnt = 64usize;
                let mut inside_flags = Vec::with_capacity(probe_cnt + 1);
                for i in 0..=probe_cnt {
                    let t = i as f64 / probe_cnt as f64;
                    let ok = if let Some((_, qa, qb, na, nb)) = refine_station(t) {
                        na.dot(nb).abs() < 1.0 - 1e-4
                            && point_on_face(fa, &surf_a, qa, tol.linear * 32.0)
                            && point_on_face(fb, &surf_b, qb, tol.linear * 32.0)
                    } else {
                        false
                    };
                    inside_flags.push(ok);
                }
                let Some(first_ok) = inside_flags.iter().position(|&b| b) else {
                    continue;
                };
                let last_ok = inside_flags.iter().rposition(|&b| b).unwrap_or(first_ok);
                if last_ok <= first_ok + 1 {
                    continue;
                }
                let refine_bound = |mut t_in: f64, mut t_out: f64| -> f64 {
                    for _ in 0..24 {
                        let tm = 0.5 * (t_in + t_out);
                        let ok = if let Some((_, qa, qb, _, _)) = refine_station(tm) {
                            point_on_face(fa, &surf_a, qa, tol.linear * 0.1)
                                && point_on_face(fb, &surf_b, qb, tol.linear * 0.1)
                        } else {
                            false
                        };
                        if ok {
                            t_in = tm;
                        } else {
                            t_out = tm;
                        }
                    }
                    t_in
                };
                t_start = if first_ok > 0 {
                    refine_bound(
                        first_ok as f64 / probe_cnt as f64,
                        (first_ok - 1) as f64 / probe_cnt as f64,
                    )
                } else {
                    0.0
                };
                t_end = if last_ok < probe_cnt {
                    refine_bound(
                        last_ok as f64 / probe_cnt as f64,
                        (last_ok + 1) as f64 / probe_cnt as f64,
                    )
                } else {
                    1.0
                };
                if t_end - t_start <= 1e-4 {
                    continue;
                }
            }

            let mut centers = Vec::with_capacity(n_samples + 1);
            let mut qa_pts = Vec::with_capacity(n_samples + 1);
            let mut qb_pts = Vec::with_capacity(n_samples + 1);
            let mut na_mid = Vector3::new(0.0, 0.0, 1.0);
            let mut nb_mid = Vector3::new(0.0, 0.0, 1.0);
            let mut ok_all = true;
            for k in 0..=n_samples {
                let u = k as f64 / n_samples as f64;
                let t = t_start + (t_end - t_start) * u;
                let Some((c, qa, qb, na, nb)) = refine_station(t) else {
                    ok_all = false;
                    break;
                };
                if na.dot(nb).abs() >= 1.0 - 1e-4 {
                    ok_all = false;
                    break;
                }
                if k == n_samples / 2 {
                    na_mid = na;
                    nb_mid = nb;
                }
                centers.push(c);
                qa_pts.push(qa);
                qb_pts.push(qb);
            }
            if !ok_all {
                continue;
            }
            let mid_idx = n_samples / 2;
            if !point_on_face(fa, &surf_a, qa_pts[mid_idx], tolerance.linear * 32.0)
                || !point_on_face(fb, &surf_b, qb_pts[mid_idx], tolerance.linear * 32.0)
            {
                continue;
            }
            if branch.closed {
                centers[n_samples] = centers[0];
                qa_pts[n_samples] = qa_pts[0];
                qb_pts[n_samples] = qb_pts[0];
            }
            solved = Some(SolvedSpine {
                sign,
                closed: branch.closed,
                centers,
                qa_pts,
                qb_pts,
                n_a_mid: na_mid,
                n_b_mid: nb_mid,
            });
            break;
        }
        if solved.is_some() {
            break;
        }
    }

    let sol = solved.ok_or_else(|| {
        refuse("no valid rolling-ball contact rail exists between the two faces at this radius")
    })?;
    let convex = sol.sign < 0.0;
    let closed = sol.closed;
    let mid_p = sol.qa_pts[sol.qa_pts.len() / 2].midpoint(sol.qb_pts[sol.qb_pts.len() / 2]);
    let radii = vec![radius; sol.centers.len()];
    let rib = build_ribbon_from_samples_with_continuity(
        e_ac_id,
        fa.clone(),
        fb.clone(),
        surf_a.clone(),
        surf_b.clone(),
        sol.n_a_mid,
        sol.n_b_mid,
        convex,
        closed,
        mid_p,
        sol.centers,
        sol.qa_pts,
        sol.qb_pts,
        radii,
        BlendContinuity::G1Circular,
        tol,
    )?;

    // Parting on `fa` and `fb`: relimit along contact rails, keeping the subface furthest from the
    // absorbed bridge edges (`e_ac_id` / `e_bc_id`).
    let ctx = parting::PartingContext::default();
    let f_dom_a = parting::PartingContext::face_domain(body, fa);
    let f_dom_b = parting::PartingContext::face_domain(body, fb);
    let pc_a =
        parting::PartingContext::project_curve_pcurve(&surf_a, f_dom_a, &rib.rail_a_curve, tol)
            .ok_or_else(|| refuse("failed to project face-to-face rail onto face_a"))?;
    let pc_b =
        parting::PartingContext::project_curve_pcurve(&surf_b, f_dom_b, &rib.rail_b_curve, tol)
            .ok_or_else(|| refuse("failed to project face-to-face rail onto face_b"))?;

    let mut split_body = body.clone();
    for target_id in [fa.id, fb.id] {
        let Some(surf) = find_face(&split_body, target_id)
            .and_then(|f| split_body.surface(f.surface))
            .cloned()
        else {
            continue;
        };
        let dom = find_face(&split_body, target_id)
            .and_then(|f| parting::PartingContext::face_domain(&split_body, f));
        let mut updates: Vec<(usize, usize, cadio_model::PCurve)> = Vec::new();
        if let Some(f) = find_face(&split_body, target_id) {
            for (li, l) in f.loops.iter().enumerate() {
                for (ci, c) in l.coedges.iter().enumerate() {
                    if c.pcurve.is_none()
                        && let Some(e) = split_body.edge(c.edge)
                        && let Some(ec) = split_body.curve(e.curve)
                        && let Some(pc) =
                            parting::PartingContext::project_curve_pcurve(&surf, dom, ec, tol)
                    {
                        updates.push((li, ci, pc));
                    }
                }
            }
        }
        if let Some(f) = split_body
            .shells
            .iter_mut()
            .flat_map(|s| s.faces.iter_mut())
            .find(|f| f.id == target_id)
        {
            for (li, ci, pc) in updates {
                f.loops[li].coedges[ci].pcurve = Some(pc);
            }
        }
    }

    let relimit_away_from = |face: &Face,
                             surf: &SurfaceDef,
                             rail: &CurveDef,
                             pc: &cadio_model::PCurve,
                             bridge_edge_id: EntityId|
     -> Result<(Face, Body), KernelError> {
        let (pu, pv) = surf.period();
        let is_seam = closed
            && (pu.is_some_and(|p| (pc.point_at(1.0).x - pc.point_at(0.0).x).abs() > 0.5 * p)
                || pv.is_some_and(|p| (pc.point_at(1.0).y - pc.point_at(0.0).y).abs() > 0.5 * p));
        let bridge_curve = body.edge(bridge_edge_id).and_then(|e| body.curve(e.curve));
        let bridge_mid = bridge_curve.map_or(mid_p, |c| c.point_at(0.5));
        if !is_seam {
            let split = crate::face_split::SplitCurve::new(rail.clone(), pc.clone(), closed);
            if let Ok(res) = ctx.relimit_face(&split_body, face.id, &[split], tol)
                && let Some(kept) = pick_relimit_subface(&res, bridge_curve, bridge_mid, tol.linear)
            {
                return Ok((kept, res.sheet));
            }
        }
        Err(refuse(format!(
            "face-to-face parting relimit failed on Face({})",
            face.id.value()
        )))
    };

    let (kept_a, sheet_a) = relimit_away_from(fa, &surf_a, &rib.rail_a_curve, &pc_a, e_ac_id)?;
    let (kept_b, sheet_b) = relimit_away_from(fb, &surf_b, &rib.rail_b_curve, &pc_b, e_bc_id)?;

    let fc_edges: BTreeSet<u64> = fc
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge.value())
        .collect();
    let fc_verts: BTreeSet<u64> = fc
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .filter_map(|c| body.edge(c.edge))
        .flat_map(|e| e.vertices)
        .map(|v| v.value())
        .collect();

    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance: tol,
        vertices: body
            .vertices
            .iter()
            .filter(|v| !fc_verts.contains(&v.id.value()))
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|e| !fc_edges.contains(&e.id.value()))
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };

    let sew_edge = |sink: &mut Sink,
                    sheet: &Body,
                    se_id: EntityId|
     -> Result<(EntityId, bool), KernelError> {
        let se = sheet.edge(se_id).ok_or(KernelError::Degenerate {
            what: "split sheet missing edge",
        })?;
        let p0 = sheet
            .vertex(se.vertices[0])
            .map(|v| v.point)
            .ok_or(KernelError::Degenerate {
                what: "split sheet missing vertex",
            })?;
        let p1 = sheet
            .vertex(se.vertices[1])
            .map(|v| v.point)
            .ok_or(KernelError::Degenerate {
                what: "split sheet missing vertex",
            })?;
        let sc = sheet.curve(se.curve).ok_or(KernelError::Degenerate {
            what: "split sheet missing curve",
        })?;
        let pm = sc.point_at(0.5);
        let reach = tol.linear * 32.0;
        for existing in &sink.edges {
            let ep0 = sink.point_of(existing.vertices[0]);
            let ep1 = sink.point_of(existing.vertices[1]);
            let epm = sink.curves.get(existing.curve.0).map(|c| c.point_at(0.5));
            if let (Some(ep0), Some(ep1), Some(epm)) = (ep0, ep1, epm)
                && epm.distance(pm) <= reach
            {
                if ep0.distance(p0) <= reach && ep1.distance(p1) <= reach {
                    return Ok((existing.id, false));
                }
                if ep0.distance(p1) <= reach && ep1.distance(p0) <= reach {
                    return Ok((existing.id, true));
                }
            }
        }
        let v0 = sink.vertex_at(p0);
        let v1 = sink.vertex_at(p1);
        let new_id = sink.push_edge(sc.clone(), [v0, v1]);
        Ok((new_id, false))
    };

    let rebuild_subface =
        |sink: &mut Sink, sheet: &Body, sub: &Face, orig: &Face| -> Result<Face, KernelError> {
            let mut loops = Vec::with_capacity(sub.loops.len());
            for l in &sub.loops {
                let mut coedges = Vec::with_capacity(l.coedges.len());
                for c in &l.coedges {
                    let (eid, flipped) = sew_edge(sink, sheet, c.edge)?;
                    let sense = if flipped { c.sense.flipped() } else { c.sense };
                    let pc = c
                        .pcurve
                        .as_ref()
                        .map(|p| if flipped { flip_pcurve(p) } else { p.clone() });
                    coedges.push(Coedge {
                        edge: eid,
                        sense,
                        pcurve: pc,
                    });
                }
                loops.push(Loop {
                    coedges,
                    split: l.split,
                    internal: l.internal,
                });
            }
            Ok(Face {
                id: orig.id,
                surface: orig.surface,
                sense: orig.sense,
                loops,
                domain: sub.domain,
                tolerance: orig.tolerance,
            })
        };

    let mut new_fa = rebuild_subface(&mut sink, &sheet_a, &kept_a, fa)?;
    let mut new_fb = rebuild_subface(&mut sink, &sheet_b, &kept_b, fb)?;
    ensure_face_pcurves(&sink, &mut new_fa, tol);
    ensure_face_pcurves(&sink, &mut new_fb, tol);

    let first_new_id = first_free_id(body);
    let find_rail_edge = |face: &Face, rail_curve: &CurveDef| -> Result<EntityId, KernelError> {
        let pm = rail_curve.point_at(0.5);
        face.loops
            .iter()
            .flat_map(|l| &l.coedges)
            .map(|c| c.edge)
            .filter(|eid| eid.value() >= first_new_id)
            .filter_map(|eid| {
                let e = sink.edges.iter().find(|e| e.id == eid)?;
                let epm = sink.curves.get(e.curve.0)?.point_at(0.5);
                Some((epm.distance(pm), eid))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, eid)| eid)
            .ok_or(KernelError::Degenerate {
                what: "face-to-face rail edge missing in sink",
            })
    };
    let rail_edge_a = find_rail_edge(&new_fa, &rib.rail_a_curve)?;
    let rail_edge_b = find_rail_edge(&new_fb, &rib.rail_b_curve)?;

    let mut rib_nurbs = rib.ribbon_nurbs.clone();
    for side in [
        crate::nurbs_ops::SurfaceSide::LowV,
        crate::nurbs_ops::SurfaceSide::HighV,
    ] {
        extrapolate_surface_if_low_span(&mut rib_nurbs, side, 0.05);
    }
    let (r_du, r_dv) = rib_nurbs.domain();
    let rib_dom = Domain::new(r_du[0], r_du[1], r_dv[0], r_dv[1]);
    let rib_surf = SurfaceDef::Nurbs(Box::new(rib_nurbs.clone()));
    let v_low = rib_surf
        .closest_point(rib.rail_a_curve.point_at(0.5), Some(rib_dom), tol.linear)
        .map_or(r_dv[0], |p| p.v);
    let _v_high = rib_surf
        .closest_point(rib.rail_b_curve.point_at(0.5), Some(rib_dom), tol.linear)
        .map_or(r_dv[1], |p| p.v);

    let ra_sense = new_fa
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .find(|c| c.edge == rail_edge_a)
        .map_or(Sense::Forward, |c| c.sense.flipped());
    let rib_n_mid = rib_surf
        .eval(0.5 * (r_du[0] + r_du[1]), v_low)
        .normal
        .normalized()
        .unwrap_or(rib.n_a_mid);
    let rib_sense = if rib_n_mid.dot(rib.n_a_mid) >= 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };

    let n_u = rib.ctrl_a.len();
    let mut end_arcs: Vec<(EntityId, Point3, Point3)> = Vec::new();
    let mut extra_faces: Vec<Face> = Vec::new();

    if closed {
        let Ok((rib_0, rib_1)) = crate::nurbs_ops::split_surface_u(&rib_nurbs, 0.5) else {
            return Err(refuse("failed to split closed face-to-face ribbon"));
        };
        let ra_idx =
            sink.edges
                .iter()
                .position(|e| e.id == rail_edge_a)
                .ok_or(KernelError::Degenerate {
                    what: "missing rail_edge_a",
                })?;
        let CurveDef::Nurbs(ra_nurbs) = sink.curves[sink.edges[ra_idx].curve.0].clone() else {
            return Err(refuse("closed face-to-face rail is not NURBS"));
        };
        let rb_idx =
            sink.edges
                .iter()
                .position(|e| e.id == rail_edge_b)
                .ok_or(KernelError::Degenerate {
                    what: "missing rail_edge_b",
                })?;
        let CurveDef::Nurbs(rb_nurbs) = sink.curves[sink.edges[rb_idx].curve.0].clone() else {
            return Err(refuse("closed face-to-face rail B is not NURBS"));
        };
        let (ra_0, ra_1) = crate::nurbs_ops::split_curve(&ra_nurbs, 0.5)?;
        let (rb_0, rb_1) = crate::nurbs_ops::split_curve(&rb_nurbs, 0.5)?;
        let va0 = sink.vertex_at(ra_0.point_at(0.0));
        let va1 = sink.vertex_at(ra_0.point_at(1.0));
        let vb0 = sink.vertex_at(rb_0.point_at(0.0));
        let vb1 = sink.vertex_at(rb_0.point_at(1.0));
        let ea0 = sink.push_edge(CurveDef::Nurbs(ra_0.clone()), [va0, va1]);
        let ea1 = sink.push_edge(CurveDef::Nurbs(ra_1.clone()), [va1, va0]);
        let eb0 = sink.push_edge(CurveDef::Nurbs(rb_0.clone()), [vb0, vb1]);
        let eb1 = sink.push_edge(CurveDef::Nurbs(rb_1.clone()), [vb1, vb0]);

        let replace_pair = |f: &mut Face, old_e: EntityId, pair: [EntityId; 2]| {
            for l in &mut f.loops {
                let mut nc = Vec::with_capacity(l.coedges.len() + 1);
                for c in &l.coedges {
                    if c.edge == old_e {
                        match c.sense {
                            Sense::Forward => {
                                nc.push(Coedge {
                                    edge: pair[0],
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                                nc.push(Coedge {
                                    edge: pair[1],
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                            }
                            Sense::Reversed => {
                                nc.push(Coedge {
                                    edge: pair[1],
                                    sense: Sense::Reversed,
                                    pcurve: None,
                                });
                                nc.push(Coedge {
                                    edge: pair[0],
                                    sense: Sense::Reversed,
                                    pcurve: None,
                                });
                            }
                        }
                    } else {
                        nc.push(c.clone());
                    }
                }
                l.coedges = nc;
            }
        };
        replace_pair(&mut new_fa, rail_edge_a, [ea0, ea1]);
        replace_pair(&mut new_fb, rail_edge_b, [eb0, eb1]);
        if rb_0.point_at(0.5).distance(rib.rail_b_curve.point_at(0.25))
            > rb_0.point_at(0.5).distance(rib.rail_b_curve.point_at(0.75))
        {
            // Keep `eb0` aligned with `rib_0` (first half of `rib_nurbs`).
        }
        let seam_0_curve = CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(
                rib_0.degree_v,
                rib_0.control[0].clone(),
                rib_0.weights[0].clone(),
                rib_0.knots_v.clone(),
            )
            .map_err(|_| KernelError::Degenerate {
                what: "closed ribbon seam 0 failed",
            })?,
        );
        let last_u = rib_0.control.len() - 1;
        let seam_1_curve = CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(
                rib_0.degree_v,
                rib_0.control[last_u].clone(),
                rib_0.weights[last_u].clone(),
                rib_0.knots_v.clone(),
            )
            .map_err(|_| KernelError::Degenerate {
                what: "closed ribbon seam 1 failed",
            })?,
        );
        let es0 = sink.push_edge(seam_0_curve, [va0, vb0]);
        let es1 = sink.push_edge(seam_1_curve, [va1, vb1]);
        let make_half = |sink: &mut Sink,
                         mut hs: NurbsSurface,
                         ea: EntityId,
                         eb: EntityId,
                         s_start: EntityId,
                         s_end: EntityId| {
            for side in [
                crate::nurbs_ops::SurfaceSide::LowU,
                crate::nurbs_ops::SurfaceSide::HighU,
                crate::nurbs_ops::SurfaceSide::LowV,
                crate::nurbs_ops::SurfaceSide::HighV,
            ] {
                extrapolate_surface_if_low_span(&mut hs, side, 0.02);
            }
            let (du, dv) = hs.domain();
            let dom = Domain::new(du[0], du[1], dv[0], dv[1]);
            let sdef = SurfaceDef::Nurbs(Box::new(hs));
            let sref = sink.push_surface(sdef);
            let ea_verts = sink
                .edges
                .iter()
                .find(|e| e.id == ea)
                .map(|e| e.vertices)
                .unwrap_or([va0, va1]);
            let end_v = if ra_sense == Sense::Forward {
                ea_verts[1]
            } else {
                ea_verts[0]
            };
            let s_end_e = if end_v == va1 { s_end } else { s_start };
            let s_start_e = if end_v == va1 { s_start } else { s_end };
            let eb_verts = sink
                .edges
                .iter()
                .find(|e| e.id == eb)
                .map(|e| e.vertices)
                .unwrap_or([vb0, vb1]);
            let vb_at_end = if end_v == va1 { vb1 } else { vb0 };
            let eb_sense = if eb_verts[0] == vb_at_end {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            Face {
                id: sink.builder.id(),
                surface: sref,
                sense: rib_sense,
                loops: vec![Loop {
                    coedges: vec![
                        Coedge {
                            edge: ea,
                            sense: ra_sense,
                            pcurve: None,
                        },
                        Coedge {
                            edge: s_end_e,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: eb,
                            sense: eb_sense,
                            pcurve: None,
                        },
                        Coedge {
                            edge: s_start_e,
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                    split: None,
                    internal: false,
                }],
                domain: Some(dom),
                tolerance: tol,
            }
        };
        let f0 = make_half(&mut sink, rib_0, ea0, eb0, es0, es1);
        let f1 = make_half(&mut sink, rib_1, ea1, eb1, es1, es0);
        extra_faces.push(f0);
        extra_faces.push(f1);
    } else {
        let ra_verts = sink
            .edges
            .iter()
            .find(|e| e.id == rail_edge_a)
            .map(|e| e.vertices)
            .ok_or(KernelError::Degenerate {
                what: "rail_edge_a missing",
            })?;
        let (va0, va1) = {
            let p0 = sink.point_of(ra_verts[0]).unwrap_or(rib.ctrl_a[0]);
            let p1 = sink.point_of(ra_verts[1]).unwrap_or(rib.ctrl_a[n_u - 1]);
            if p0.distance(rib.ctrl_a[0]) <= p1.distance(rib.ctrl_a[0]) {
                (ra_verts[0], ra_verts[1])
            } else {
                (ra_verts[1], ra_verts[0])
            }
        };
        let rb_verts = sink
            .edges
            .iter()
            .find(|e| e.id == rail_edge_b)
            .map(|e| e.vertices)
            .ok_or(KernelError::Degenerate {
                what: "rail_edge_b missing",
            })?;
        let (vb0, vb1) = {
            let p0 = sink.point_of(rb_verts[0]).unwrap_or(rib.ctrl_b[0]);
            let p1 = sink.point_of(rb_verts[1]).unwrap_or(rib.ctrl_b[n_u - 1]);
            if p0.distance(rib.ctrl_b[0]) <= p1.distance(rib.ctrl_b[0]) {
                (rb_verts[0], rb_verts[1])
            } else {
                (rb_verts[1], rb_verts[0])
            }
        };
        let pa0_snap = sink.point_of(va0).unwrap_or(rib.ctrl_a[0]);
        let pb0_snap = sink.point_of(vb0).unwrap_or(rib.ctrl_b[0]);
        let pa1_snap = sink.point_of(va1).unwrap_or(rib.ctrl_a[n_u - 1]);
        let pb1_snap = sink.point_of(vb1).unwrap_or(rib.ctrl_b[n_u - 1]);
        let end_arc_0_curve =
            make_cross_section_curve(pa0_snap, pb0_snap, rib.ctrl_mid[0], rib.w_mid[0], None)?;
        let end_arc_1_curve = make_cross_section_curve(
            pa1_snap,
            pb1_snap,
            rib.ctrl_mid[n_u - 1],
            rib.w_mid[n_u - 1],
            None,
        )?;
        let end_arc_0 = sink.push_edge(end_arc_0_curve, [va0, vb0]);
        let end_arc_1 = sink.push_edge(end_arc_1_curve, [va1, vb1]);
        let ra_end = if ra_sense == Sense::Forward {
            ra_verts[1]
        } else {
            ra_verts[0]
        };
        let end_at_1 = ra_end == va1;
        let (end_1_e, vb_end, end_0_e) = if end_at_1 {
            (end_arc_1, vb1, end_arc_0)
        } else {
            (end_arc_0, vb0, end_arc_1)
        };
        let rb_sense = if rb_verts[0] == vb_end {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        let rib_sref = sink.push_surface(rib_surf);
        let ribbon_face = Face {
            id: sink.builder.id(),
            surface: rib_sref,
            sense: rib_sense,
            loops: vec![Loop {
                coedges: vec![
                    Coedge {
                        edge: rail_edge_a,
                        sense: ra_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: end_1_e,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: rail_edge_b,
                        sense: rb_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: end_0_e,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ],
                split: None,
                internal: false,
            }],
            domain: Some(rib_dom),
            tolerance: tol,
        };
        extra_faces.push(ribbon_face);
        end_arcs.push((end_arc_0, pa0_snap, pb0_snap));
        end_arcs.push((end_arc_1, pa1_snap, pb1_snap));
    }

    // Build replacement map for shortened boundary edges touching `fc_verts`
    let rebuilt_edge_map: BTreeMap<u64, (EntityId, bool)> = {
        let mut map = BTreeMap::new();
        for orig_e in &body.edges {
            if fc_edges.contains(&orig_e.id.value()) {
                continue;
            }
            let Some(retired_v) = orig_e
                .vertices
                .iter()
                .find(|v| fc_verts.contains(&v.value()))
                .copied()
            else {
                continue;
            };
            let kept_v = if orig_e.vertices[0] == retired_v {
                orig_e.vertices[1]
            } else {
                orig_e.vertices[0]
            };
            for candidate in new_fa
                .loops
                .iter()
                .chain(new_fb.loops.iter())
                .flat_map(|l| &l.coedges)
                .map(|c| c.edge)
            {
                if candidate.value() < first_new_id {
                    continue;
                }
                if let Some(ce) = sink.edges.iter().find(|e| e.id == candidate)
                    && ce.vertices.contains(&kept_v)
                    && let Some(new_other) = ce
                        .vertices
                        .iter()
                        .find(|&&v| v != kept_v)
                        .and_then(|&v| sink.point_of(v))
                    && end_arcs.iter().any(|&(_, pa, pb)| {
                        new_other.distance(pa) <= tol.linear * 32.0
                            || new_other.distance(pb) <= tol.linear * 32.0
                    })
                {
                    let same_dir = (orig_e.vertices[0] == kept_v && ce.vertices[0] == kept_v)
                        || (orig_e.vertices[1] == kept_v && ce.vertices[1] == kept_v);
                    map.insert(orig_e.id.value(), (ce.id, !same_dir));
                }
            }
        }
        map
    };

    let fc_bridge_ends: BTreeSet<u64> = fc
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge.value())
        .filter(|eid| *eid != e_ac_id.value() && *eid != e_bc_id.value())
        .collect();

    let mut occupants: Vec<Vec<Face>> = Vec::with_capacity(body.shells.len());
    let mut ribbon_shell = 0usize;
    for (s_idx, shell) in body.shells.iter().enumerate() {
        let mut faces_out = Vec::with_capacity(shell.faces.len() + 2);
        for f in &shell.faces {
            if f.id == fc.id {
                continue;
            }
            if f.id == fa.id {
                ribbon_shell = s_idx;
                faces_out.push(new_fa.clone());
            } else if f.id == fb.id {
                faces_out.push(new_fb.clone());
            } else {
                let mut f_cloned = f.clone();
                if !end_arcs.is_empty() {
                    for l in &mut f_cloned.loops {
                        let mut nc = Vec::with_capacity(l.coedges.len());
                        for c in &l.coedges {
                            if fc_bridge_ends.contains(&c.edge.value()) {
                                continue;
                            }
                            if let Some(&(new_id, flipped)) = rebuilt_edge_map.get(&c.edge.value())
                            {
                                let mut c2 = c.clone();
                                c2.edge = new_id;
                                if flipped {
                                    c2.sense = c2.sense.flipped();
                                }
                                c2.pcurve = None;
                                nc.push(c2);
                            } else {
                                nc.push(c.clone());
                            }
                        }
                        l.coedges = nc;
                    }
                    for &(arc_edge, pa, pb) in &end_arcs {
                        for l in &mut f_cloned.loops {
                            let n_c = l.coedges.len();
                            if n_c == 0 {
                                continue;
                            }
                            let mut patched = Vec::with_capacity(n_c + 1);
                            for ci in 0..n_c {
                                let c = &l.coedges[ci];
                                patched.push(c.clone());
                                let next_c = &l.coedges[(ci + 1) % n_c];
                                let c_end = sink.edges.iter().find(|e| e.id == c.edge).map(|e| {
                                    if c.sense == Sense::Forward {
                                        e.vertices[1]
                                    } else {
                                        e.vertices[0]
                                    }
                                });
                                let next_start =
                                    sink.edges.iter().find(|e| e.id == next_c.edge).map(|e| {
                                        if next_c.sense == Sense::Forward {
                                            e.vertices[0]
                                        } else {
                                            e.vertices[1]
                                        }
                                    });
                                if let (Some(ce), Some(ns)) = (c_end, next_start)
                                    && ce != ns
                                    && let (Some(p0), Some(p1)) =
                                        (sink.point_of(ce), sink.point_of(ns))
                                {
                                    if p0.distance(pa) <= tol.linear * 32.0
                                        && p1.distance(pb) <= tol.linear * 32.0
                                    {
                                        patched.push(Coedge {
                                            edge: arc_edge,
                                            sense: Sense::Forward,
                                            pcurve: None,
                                        });
                                    } else if p0.distance(pb) <= tol.linear * 32.0
                                        && p1.distance(pa) <= tol.linear * 32.0
                                    {
                                        patched.push(Coedge {
                                            edge: arc_edge,
                                            sense: Sense::Reversed,
                                            pcurve: None,
                                        });
                                    }
                                }
                            }
                            l.coedges = patched;
                        }
                    }
                }
                ensure_face_pcurves(&sink, &mut f_cloned, tol);
                faces_out.push(f_cloned);
            }
        }
        occupants.push(faces_out);
    }
    if let Some(shell) = occupants.get_mut(ribbon_shell) {
        shell.extend(extra_faces);
    }

    let mut deleted: Vec<EntityId> = fc_edges.into_iter().map(EntityId::new).collect();
    deleted.push(fc.id);
    let live: BTreeSet<u64> = occupants
        .iter()
        .flatten()
        .flat_map(|f| f.loops.iter())
        .flat_map(|l| l.coedges.iter())
        .map(|c| c.edge.value())
        .collect();
    sink.edges.retain(|e| {
        if live.contains(&e.id.value()) {
            true
        } else {
            deleted.push(e.id);
            false
        }
    });
    let live_v: BTreeSet<u64> = sink
        .edges
        .iter()
        .flat_map(|e| e.vertices.into_iter())
        .map(|v| v.value())
        .collect();
    sink.vertices.retain(|v| live_v.contains(&v.id.value()));
    let mut journal = sink.builder.take_journal().unwrap_or_default();
    for e in deleted {
        journal.deleted(e);
    }
    let body_id = sink.builder.id();
    let mut out = Body {
        id: body_id,
        kind: BodyKind::Solid,
        sweep: None,
        shells: occupants.into_iter().map(|faces| Shell { faces }).collect(),
        edges: sink.edges,
        vertices: sink.vertices,
        surfaces: sink.surfaces,
        curves: sink.curves,
        tolerance: tol,
    };
    wind_outward(&mut out);
    crate::pcurve::fill_pcurves(&mut out);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(BlendResult { body: out, journal })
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlendContinuity {
    /// Standard circular-arc cross-section (`G1` tangent-continuous to both support faces).
    G1Circular,
    /// Degree-5 curvature-continuous cross-section (`G2` tangent- and curvature-continuous to both support faces).
    G2Curvature,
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

/// Fillet one or more edges using a variable [`RadiusLaw`] and explicit [`BlendContinuity`].
pub fn fillet_edges_variable_with_continuity(
    body: &Body,
    edges: &[EntityId],
    law: RadiusLaw,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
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

/// Fillet all `N >= 3` edges converging at `vertex` with `radius`, trimming each ribbon back by
/// `setback` from `vertex` and closing the `2N`-edge setback loop with `nurbs_ops::fill_n_sided_patch`.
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

/// Tritangent 3-face fillet: rolls a variable-radius ball tangent to `face_a`, `face_b`, and
/// `face_c_remove`, removes `face_c_remove`, trims `face_a` and `face_b` to the contact rails,
/// and sews the resulting blend face into a closed solid.
pub fn fillet_tritangent(
    body: &Body,
    face_a: EntityId,
    face_b: EntityId,
    face_c_remove: EntityId,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    use crate::surface_eval::SurfaceEval;

    if body.kind != BodyKind::Solid {
        return Err(refuse(
            "a tritangent fillet rebuilds the closed boundary of a solid, and this body is not one",
        ));
    }
    if face_a == face_b || face_a == face_c_remove || face_b == face_c_remove {
        return Err(KernelError::Degenerate {
            what: "a tritangent fillet needs three distinct faces",
        });
    }
    let fa = find_face(body, face_a).ok_or(KernelError::Degenerate {
        what: "tritangent fillet names a face_a this body does not have",
    })?;
    let fb = find_face(body, face_b).ok_or(KernelError::Degenerate {
        what: "tritangent fillet names a face_b this body does not have",
    })?;
    let fc = find_face(body, face_c_remove).ok_or(KernelError::Degenerate {
        what: "tritangent fillet names a face_c_remove this body does not have",
    })?;
    let surf_a = body
        .surface(fa.surface)
        .ok_or(KernelError::Degenerate {
            what: "face_a states no surface",
        })?
        .clone();
    let surf_b = body
        .surface(fb.surface)
        .ok_or(KernelError::Degenerate {
            what: "face_b states no surface",
        })?
        .clone();
    let surf_c = body
        .surface(fc.surface)
        .ok_or(KernelError::Degenerate {
            what: "face_c_remove states no surface",
        })?
        .clone();

    let tol = stated(body, tolerance);
    let index = body.index();
    let find_shared = |f1: EntityId, f2: EntityId| -> Option<EntityId> {
        body.edges
            .iter()
            .find(|e| {
                let fs = index.faces_of_edge(e.id);
                fs.contains(&f1) && fs.contains(&f2)
            })
            .map(|e| e.id)
    };
    let e_ac_id = find_shared(face_a, face_c_remove).ok_or_else(|| {
        refuse("tritangent fillet requires face_a and face_c_remove to share an edge")
    })?;
    let e_bc_id = find_shared(face_b, face_c_remove).ok_or_else(|| {
        refuse("tritangent fillet requires face_b and face_c_remove to share an edge")
    })?;
    let e_ac = body.edge(e_ac_id).ok_or(KernelError::Degenerate {
        what: "missing shared edge e_ac",
    })?;
    let e_bc = body.edge(e_bc_id).ok_or(KernelError::Degenerate {
        what: "missing shared edge e_bc",
    })?;
    let c_ac = body
        .curve(e_ac.curve)
        .ok_or(KernelError::Degenerate {
            what: "missing curve on e_ac",
        })?
        .clone();
    let c_bc = body
        .curve(e_bc.curve)
        .ok_or(KernelError::Degenerate {
            what: "missing curve on e_bc",
        })?
        .clone();

    let closed = e_ac.vertices[0] == e_ac.vertices[1] && e_bc.vertices[0] == e_bc.vertices[1];
    let bc_flip = c_bc.point_at(1.0).distance(c_ac.point_at(0.0))
        < c_bc.point_at(0.0).distance(c_ac.point_at(0.0));
    let eval_bc = |s: f64| -> Point3 {
        let u = if bc_flip { 1.0 - s } else { s };
        c_bc.point_at(u)
    };
    let spine_pt = |s: f64| -> Point3 { c_ac.point_at(s).midpoint(eval_bc(s)) };

    // Determine signs (convex = -1, concave = +1) at midpoint s = 0.5
    let p_mid_ac = c_ac.point_at(0.5);
    let p_mid_bc = eval_bc(0.5);
    let _t_mid = (spine_pt(0.501) - spine_pt(0.499))
        .normalized()
        .ok_or_else(|| refuse("tritangent spine has degenerate tangent at midpoint"))?;
    let proj_a0 = surf_a
        .closest_point(p_mid_ac, fa.domain, tol.linear)
        .ok_or_else(|| refuse("tritangent cannot project onto face_a"))?;
    let proj_b0 = surf_b
        .closest_point(p_mid_bc, fb.domain, tol.linear)
        .ok_or_else(|| refuse("tritangent cannot project onto face_b"))?;
    let proj_c0 = surf_c
        .closest_point(spine_pt(0.5), fc.domain, tol.linear)
        .ok_or_else(|| refuse("tritangent cannot project onto face_c_remove"))?;
    let na_mid = outward_normal_at(&surf_a, fa.sense, proj_a0.u, proj_a0.v)
        .ok_or_else(|| refuse("degenerate normal on face_a"))?;
    let nb_mid = outward_normal_at(&surf_b, fb.sense, proj_b0.u, proj_b0.v)
        .ok_or_else(|| refuse("degenerate normal on face_b"))?;
    let nc_mid = outward_normal_at(&surf_c, fc.sense, proj_c0.u, proj_c0.v)
        .ok_or_else(|| refuse("degenerate normal on face_c_remove"))?;

    let span_c = p_mid_bc - p_mid_ac;
    let in_c_a = (span_c - nc_mid * span_c.dot(nc_mid))
        .normalized()
        .unwrap_or(na_mid * -1.0);
    let sign_a = if in_c_a.dot(na_mid) < 0.0 { -1.0 } else { 1.0 };
    let sign_b = if (in_c_a * -1.0).dot(nb_mid) < 0.0 {
        -1.0
    } else {
        1.0
    };
    let sign_c = if in_c_a.dot(na_mid) < 0.0 { -1.0 } else { 1.0 };

    // Solve (O(s), r(s)) at each station s_k via 4x4 Newton-Raphson
    let n_samples = adaptive_spine_samples(spine_pt, None, closed, tol);
    let mut centers = Vec::with_capacity(n_samples + 1);
    let mut qa_pts = Vec::with_capacity(n_samples + 1);
    let mut qb_pts = Vec::with_capacity(n_samples + 1);
    let mut qc_pts = Vec::with_capacity(n_samples + 1);
    let mut prev_sol: Option<(Point3, f64)> = None;

    for k in 0..=n_samples {
        let s = k as f64 / n_samples as f64;
        let pk = spine_pt(s);
        let h = 1e-4;
        let tk = if closed {
            let sm = if s - h < 0.0 { s - h + 1.0 } else { s - h };
            let sp = if s + h > 1.0 { s + h - 1.0 } else { s + h };
            (spine_pt(sp) - spine_pt(sm)).normalized()
        } else {
            (spine_pt((s + h).min(1.0)) - spine_pt((s - h).max(0.0))).normalized()
        }
        .ok_or_else(|| refuse("tritangent spine has degenerate tangent"))?;

        let (mut c, mut r) = if let Some((pc, pr)) = prev_sol {
            (pc + (pk - spine_pt((k - 1) as f64 / n_samples as f64)), pr)
        } else {
            let pa0 = surf_a
                .closest_point(c_ac.point_at(s), fa.domain, tol.linear)
                .ok_or_else(|| refuse("closest_point failed on face_a"))?;
            let pb0 = surf_b
                .closest_point(eval_bc(s), fb.domain, tol.linear)
                .ok_or_else(|| refuse("closest_point failed on face_b"))?;
            let pc0 = surf_c
                .closest_point(pk, fc.domain, tol.linear)
                .ok_or_else(|| refuse("closest_point failed on face_c_remove"))?;
            let na0 = outward_normal_at(&surf_a, fa.sense, pa0.u, pa0.v).unwrap_or(na_mid);
            let nb0 = outward_normal_at(&surf_b, fb.sense, pb0.u, pb0.v).unwrap_or(nb_mid);
            let nc0 = outward_normal_at(&surf_c, fc.sense, pc0.u, pc0.v).unwrap_or(nc_mid);
            let init = solve4([
                [
                    na0.x,
                    na0.y,
                    na0.z,
                    -sign_a,
                    na0.dot(Vector3::from(pa0.point)),
                ],
                [
                    nb0.x,
                    nb0.y,
                    nb0.z,
                    -sign_b,
                    nb0.dot(Vector3::from(pb0.point)),
                ],
                [
                    nc0.x,
                    nc0.y,
                    nc0.z,
                    -sign_c,
                    nc0.dot(Vector3::from(pc0.point)),
                ],
                [tk.x, tk.y, tk.z, 0.0, tk.dot(Vector3::from(pk))],
            ])
            .ok_or_else(|| {
                refuse("tritangent faces are linearly dependent so no rolling ball fits all three")
            })?;
            (
                Point3::new(init[0], init[1], init[2]),
                init[3].abs().max(tol.linear),
            )
        };

        let mut qa = c_ac.point_at(s);
        let mut qb = eval_bc(s);
        let mut qc = pk;
        let mut converged = false;
        for _ in 0..24 {
            let pa = surf_a
                .closest_point(c, None, tol.linear * 0.01)
                .ok_or_else(|| refuse("closest_point failed during tritangent Newton on face_a"))?;
            let pb = surf_b
                .closest_point(c, None, tol.linear * 0.01)
                .ok_or_else(|| refuse("closest_point failed during tritangent Newton on face_b"))?;
            let pc = surf_c
                .closest_point(c, None, tol.linear * 0.01)
                .ok_or_else(|| refuse("closest_point failed during tritangent Newton on face_c"))?;
            let na = outward_normal_at(&surf_a, fa.sense, pa.u, pa.v)
                .ok_or_else(|| refuse("degenerate normal on face_a"))?;
            let nb = outward_normal_at(&surf_b, fb.sense, pb.u, pb.v)
                .ok_or_else(|| refuse("degenerate normal on face_b"))?;
            let nc = outward_normal_at(&surf_c, fc.sense, pc.u, pc.v)
                .ok_or_else(|| refuse("degenerate normal on face_c"))?;
            qa = pa.point;
            qb = pb.point;
            qc = pc.point;
            let f0 = (c - qa).dot(na) - sign_a * r;
            let f1 = (c - qb).dot(nb) - sign_b * r;
            let f2 = (c - qc).dot(nc) - sign_c * r;
            let f3 = (c - pk).dot(tk);
            let err = f0.abs().max(f1.abs()).max(f2.abs()).max(f3.abs());
            if err <= tol.linear * 1e-2 {
                converged = true;
                break;
            }
            let Some(delta) = solve4([
                [na.x, na.y, na.z, -sign_a, -f0],
                [nb.x, nb.y, nb.z, -sign_b, -f1],
                [nc.x, nc.y, nc.z, -sign_c, -f2],
                [tk.x, tk.y, tk.z, 0.0, -f3],
            ]) else {
                break;
            };
            c = Point3::new(c.x + delta[0], c.y + delta[1], c.z + delta[2]);
            r = (r + delta[3]).max(tol.linear);
        }
        if !converged || !(r.is_finite() && r > tol.linear) {
            return Err(refuse(format!(
                "tritangent rolling ball failed to converge at s={s:.3}"
            )));
        }
        prev_sol = Some((c, r));
        centers.push(c);
        qa_pts.push(qa);
        qb_pts.push(qb);
        qc_pts.push(qc);
    }

    if closed {
        centers[n_samples] = centers[0];
        qa_pts[n_samples] = qa_pts[0];
        qb_pts[n_samples] = qb_pts[0];
        qc_pts[n_samples] = qc_pts[0];
    }

    let eval_piecewise = |pts: &[Point3], t: f64| -> Point3 {
        let s = (t.clamp(0.0, 1.0) * (pts.len() - 1) as f64).min((pts.len() - 1) as f64);
        let idx = (s.floor() as usize).min(pts.len() - 2);
        let frac = s - idx as f64;
        Point3::new(
            pts[idx].x + (pts[idx + 1].x - pts[idx].x) * frac,
            pts[idx].y + (pts[idx + 1].y - pts[idx].y) * frac,
            pts[idx].z + (pts[idx + 1].z - pts[idx].z) * frac,
        )
    };

    let spans = n_samples.clamp(6, 24);
    let n_u = spans + 3;
    let knots_u = uniform_cubic_knots(spans);
    let ctrl_a = fit_uniform_cubic(|t| eval_piecewise(&qa_pts, t), spans)?;
    let ctrl_b = fit_uniform_cubic(|t| eval_piecewise(&qb_pts, t), spans)?;
    let ctrl_qc = fit_uniform_cubic(|t| eval_piecewise(&qc_pts, t), spans)?;
    let ctrl_c = fit_uniform_cubic(|t| eval_piecewise(&centers, t), spans)?;
    let rail_a_curve = CurveDef::Nurbs(
        cadio_model::NurbsCurve::new(3, ctrl_a.clone(), vec![1.0; n_u], knots_u.clone()).map_err(
            |_| KernelError::Degenerate {
                what: "tritangent rail A construction failed",
            },
        )?,
    );
    let rail_b_curve = CurveDef::Nurbs(
        cadio_model::NurbsCurve::new(3, ctrl_b.clone(), vec![1.0; n_u], knots_u.clone()).map_err(
            |_| KernelError::Degenerate {
                what: "tritangent rail B construction failed",
            },
        )?,
    );
    // 2-span rational quadratic NURBS in `v` through `[qa, m1, qc, m2, qb]` so 180 deg
    // full-round fillets (parallel face_a / face_b) are represented exactly without singularity.
    let knots_v = vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
    let mut control = Vec::with_capacity(n_u);
    let mut weights = Vec::with_capacity(n_u);
    for i in 0..n_u {
        let r_i = ctrl_a[i].distance(ctrl_c[i]).max(tol.linear);
        let d0 = (ctrl_a[i] - ctrl_c[i]).normalized().unwrap_or(na_mid);
        let dc = (ctrl_qc[i] - ctrl_c[i]).normalized().unwrap_or(nc_mid);
        let d2 = (ctrl_b[i] - ctrl_c[i]).normalized().unwrap_or(nb_mid);
        let w1 = (0.5 * (1.0 + d0.dot(dc))).max(1e-6).sqrt();
        let w2 = (0.5 * (1.0 + dc.dot(d2))).max(1e-6).sqrt();
        let bis1 = (d0 + dc).normalized().unwrap_or(d0);
        let bis2 = (dc + d2).normalized().unwrap_or(dc);
        let m1 = ctrl_c[i] + bis1 * (r_i / w1);
        let m2 = ctrl_c[i] + bis2 * (r_i / w2);
        control.push(vec![ctrl_a[i], m1, ctrl_qc[i], m2, ctrl_b[i]]);
        weights.push(vec![1.0, w1, 1.0, w2, 1.0]);
    }
    let end_c0 = control[0].clone();
    let end_w0 = weights[0].clone();
    let end_c1 = control[n_u - 1].clone();
    let end_w1 = weights[n_u - 1].clone();
    let mut rib_nurbs =
        NurbsSurface::new(3, 2, control, weights, knots_u, knots_v).map_err(|_| {
            KernelError::Degenerate {
                what: "tritangent NURBS ribbon construction failed",
            }
        })?;
    for side in [
        crate::nurbs_ops::SurfaceSide::LowV,
        crate::nurbs_ops::SurfaceSide::HighV,
    ] {
        extrapolate_surface_if_low_span(&mut rib_nurbs, side, 0.05);
    }
    let (r_du, r_dv) = rib_nurbs.domain();
    let rib_dom = Domain::new(r_du[0], r_du[1], r_dv[0], r_dv[1]);
    let rib_surf = SurfaceDef::Nurbs(Box::new(rib_nurbs));
    let rib_n_mid = rib_surf
        .eval(0.5 * (r_du[0] + r_du[1]), r_dv[0])
        .normal
        .normalized()
        .unwrap_or(na_mid);
    let rib_sense = if rib_n_mid.dot(na_mid) >= 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };

    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance: tol,
        vertices: body.vertices.clone(),
        edges: body.edges.clone(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };

    let va0 = sink.vertex_at(rail_a_curve.point_at(0.0));
    let va1 = if closed {
        va0
    } else {
        sink.vertex_at(rail_a_curve.point_at(1.0))
    };
    let vb0 = sink.vertex_at(rail_b_curve.point_at(0.0));
    let vb1 = if closed {
        vb0
    } else {
        sink.vertex_at(rail_b_curve.point_at(1.0))
    };
    let rail_edge_a = sink.push_edge(rail_a_curve.clone(), [va0, va1]);
    let rail_edge_b = sink.push_edge(rail_b_curve.clone(), [vb0, vb1]);

    // Shorten boundary edges of `fa` and `fb` that met `e_ac` / `e_bc` to end at `va0/va1` and `vb0/vb1`.
    let v_ac_start = if c_ac.point_at(0.0).distance(
        body.vertex(e_ac.vertices[0])
            .map_or(c_ac.point_at(0.0), |v| v.point),
    ) <= tol.linear * 16.0
    {
        e_ac.vertices[0]
    } else {
        e_ac.vertices[1]
    };
    let v_ac_end = if v_ac_start == e_ac.vertices[0] {
        e_ac.vertices[1]
    } else {
        e_ac.vertices[0]
    };
    let v_bc_start = if eval_bc(0.0).distance(
        body.vertex(e_bc.vertices[0])
            .map_or(eval_bc(0.0), |v| v.point),
    ) <= tol.linear * 16.0
    {
        e_bc.vertices[0]
    } else {
        e_bc.vertices[1]
    };
    let v_bc_end = if v_bc_start == e_bc.vertices[0] {
        e_bc.vertices[1]
    } else {
        e_bc.vertices[0]
    };

    if !closed {
        let mut rewire_vertex = |old_v: EntityId, new_v: EntityId, new_pt: Point3| {
            for e in &mut sink.edges {
                if e.id == e_ac_id || e.id == e_bc_id || e.id == rail_edge_a || e.id == rail_edge_b
                {
                    continue;
                }
                let mut changed = false;
                for v in &mut e.vertices {
                    if *v == old_v {
                        *v = new_v;
                        changed = true;
                    }
                }
                if changed {
                    let p0 = sink
                        .vertices
                        .iter()
                        .find(|v| v.id == e.vertices[0])
                        .map_or(new_pt, |v| v.point);
                    let p1 = sink
                        .vertices
                        .iter()
                        .find(|v| v.id == e.vertices[1])
                        .map_or(new_pt, |v| v.point);
                    let cref = CurveRef(sink.curves.len());
                    sink.curves.push(line_between(p0, p1));
                    e.curve = cref;
                }
            }
        };
        rewire_vertex(v_ac_start, va0, rail_a_curve.point_at(0.0));
        rewire_vertex(v_ac_end, va1, rail_a_curve.point_at(1.0));
        rewire_vertex(v_bc_start, vb0, rail_b_curve.point_at(0.0));
        rewire_vertex(v_bc_end, vb1, rail_b_curve.point_at(1.0));
    }

    let end_arc_knots = vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0];
    let end_arc_0_curve = CurveDef::Nurbs(
        cadio_model::NurbsCurve::new(2, end_c0, end_w0, end_arc_knots.clone()).map_err(|_| {
            KernelError::Degenerate {
                what: "tritangent end arc 0 failed",
            }
        })?,
    );
    let end_arc_0 = sink.push_edge(end_arc_0_curve, [va0, vb0]);
    let end_arc_1 = if closed {
        end_arc_0
    } else {
        let c1 = CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(2, end_c1, end_w1, end_arc_knots).map_err(|_| {
                KernelError::Degenerate {
                    what: "tritangent end arc 1 failed",
                }
            })?,
        );
        sink.push_edge(c1, [va1, vb1])
    };

    let replace_edge_in = |face: &Face, old_e: EntityId, new_e: EntityId, flip: bool| -> Face {
        let mut out = face.clone();
        for l in &mut out.loops {
            for c in &mut l.coedges {
                if c.edge == old_e {
                    c.edge = new_e;
                    if flip {
                        c.sense = c.sense.flipped();
                    }
                }
                c.pcurve = None;
            }
        }
        out
    };
    let new_fa = replace_edge_in(fa, e_ac_id, rail_edge_a, false);
    let new_fb = replace_edge_in(fb, e_bc_id, rail_edge_b, bc_flip);

    let ra_sense = new_fa
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .find(|c| c.edge == rail_edge_a)
        .map_or(Sense::Forward, |c| c.sense.flipped());
    let rb_sense = new_fb
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .find(|c| c.edge == rail_edge_b)
        .map_or(Sense::Reversed, |c| c.sense.flipped());

    let rib_surf_ref = sink.push_surface(rib_surf);
    let rib_face = Face {
        id: sink.builder.id(),
        surface: rib_surf_ref,
        sense: rib_sense,
        loops: vec![Loop {
            coedges: vec![
                Coedge {
                    edge: rail_edge_a,
                    sense: ra_sense,
                    pcurve: None,
                },
                Coedge {
                    edge: if ra_sense == Sense::Forward {
                        end_arc_1
                    } else {
                        end_arc_0
                    },
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: rail_edge_b,
                    sense: rb_sense,
                    pcurve: None,
                },
                Coedge {
                    edge: if ra_sense == Sense::Forward {
                        end_arc_0
                    } else {
                        end_arc_1
                    },
                    sense: Sense::Reversed,
                    pcurve: None,
                },
            ],
            split: None,
            internal: false,
        }],
        domain: Some(rib_dom),
        tolerance: tol,
    };

    // Identify end-cap edges of `face_c_remove` (other than `e_ac_id` and `e_bc_id`)
    let fc_other_edges: Vec<EntityId> = fc
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge)
        .filter(|&eid| eid != e_ac_id && eid != e_bc_id)
        .collect();

    let mut occupants: Vec<Vec<Face>> = Vec::with_capacity(body.shells.len());
    let mut rib_shell = 0usize;
    for (s_idx, shell) in body.shells.iter().enumerate() {
        let mut faces_out = Vec::with_capacity(shell.faces.len());
        for f in &shell.faces {
            if f.id == face_c_remove {
                rib_shell = s_idx;
                continue;
            } else if f.id == face_a {
                faces_out.push(new_fa.clone());
            } else if f.id == face_b {
                faces_out.push(new_fb.clone());
            } else {
                let mut f_cloned = f.clone();
                for &old_e in &fc_other_edges {
                    if let Some(edge_obj) = sink.edges.iter().find(|e| e.id == old_e) {
                        let [ev0, ev1] = edge_obj.vertices;
                        let target = if (ev0 == va0 && ev1 == vb0) || (ev0 == vb0 && ev1 == va0) {
                            Some((end_arc_0, ev0 == vb0))
                        } else if (ev0 == va1 && ev1 == vb1) || (ev0 == vb1 && ev1 == va1) {
                            Some((end_arc_1, ev0 == vb1))
                        } else {
                            None
                        };
                        if let Some((arc_e, flip)) = target {
                            f_cloned = replace_edge_in(&f_cloned, old_e, arc_e, flip);
                        }
                    }
                }
                for l in &mut f_cloned.loops {
                    for c in &mut l.coedges {
                        c.pcurve = None;
                    }
                }
                ensure_face_pcurves(&sink, &mut f_cloned, tolerance);
                faces_out.push(f_cloned);
            }
        }
        occupants.push(faces_out);
    }
    if let Some(shell) = occupants.get_mut(rib_shell) {
        shell.push(rib_face);
    }

    let mut gone = Vec::new();
    let live: BTreeSet<u64> = occupants
        .iter()
        .flatten()
        .flat_map(|f| f.loops.iter())
        .flat_map(|l| l.coedges.iter())
        .map(|c| c.edge.value())
        .collect();
    sink.edges.retain(|e| {
        if live.contains(&e.id.value()) {
            true
        } else {
            gone.push(e.id);
            false
        }
    });
    let live_v: BTreeSet<u64> = sink
        .edges
        .iter()
        .flat_map(|e| e.vertices.into_iter())
        .map(|v| v.value())
        .collect();
    sink.vertices.retain(|v| live_v.contains(&v.id.value()));

    let mut journal = sink.builder.take_journal().unwrap_or_default();
    journal.deleted(face_c_remove);
    for e in gone {
        journal.deleted(e);
    }
    let body_id = sink.builder.id();
    let mut out = Body {
        id: body_id,
        kind: BodyKind::Solid,
        sweep: None,
        shells: occupants.into_iter().map(|faces| Shell { faces }).collect(),
        edges: sink.edges,
        vertices: sink.vertices,
        surfaces: sink.surfaces,
        curves: sink.curves,
        tolerance: tol,
    };
    wind_outward(&mut out);
    crate::pcurve::fill_pcurves(&mut out);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(BlendResult { body: out, journal })
}

/// How a blend behaves when it encounters a keep-edge or overflows a support face.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverflowMode {
    /// Trim the blend ribbon at the parting curve against the keep-edge's adjacent face (Season I).
    TrimAtKeepEdge,
    /// Roll the blend across the keep-edge onto the adjacent face as a multi-face ribbon (Season II).
    RollOverKeepEdge,
}

/// Fillet `edges` at `radius` with explicit keep-edge / overflow relimitation (`SeasonI` trim vs
/// `SeasonII` roll-over across the keep-edge onto the adjacent face as a multi-face ribbon).
pub fn fillet_edges_with_overflow(
    body: &Body,
    edges: &[EntityId],
    keep_edges: &[EntityId],
    radius: f64,
    mode: OverflowMode,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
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
    if edges.is_empty() {
        return Err(KernelError::Degenerate {
            what: "a blend names no edge",
        });
    }
    if keep_edges.is_empty() {
        let tol = stated(body, tolerance);
        if edges.len() == 1 {
            let index = body.index();
            if let Ok(plan) = plan_of(body, &index, edges[0], Shape::Fillet(radius), tol) {
                let edge_mid = plan.points[0].midpoint(plan.points[1]);
                for side_idx in [0usize, 1usize] {
                    let sf_id = plan.sides[side_idx].face;
                    if let Some(sf) = find_face(body, sf_id) {
                        let span =
                            face_span_along_inward(body, sf, edge_mid, plan.sides[side_idx].inward);
                        if span > tol.linear && plan.setbacks[side_idx] >= span - tol.linear {
                            return Err(KernelError::unsupported(
                                Capability::FilletFourEdges,
                                format!(
                                    "blend setback overflows and absorbs Face({})",
                                    sf_id.value()
                                ),
                            ));
                        }
                    }
                }
            }
        }
        return fillet_edges(body, edges, radius, tolerance);
    }
    if edges.len() != 1 {
        return Err(refuse(
            "keep-edge overflow relimitation currently operates on one primary edge at a time",
        ));
    }
    let tol = stated(body, tolerance);
    let edge_id = edges[0];
    let index = body.index();
    let plan = plan_of(body, &index, edge_id, Shape::Fillet(radius), tol)?;
    let centre = plan.centre.ok_or(KernelError::Degenerate {
        what: "overflow fillet states no centre line",
    })?;

    // Check if any `keep_edge` lies on one of `plan.sides` and is overflowed by the setback.
    let mut overflow_target: Option<(usize, EntityId, EntityId)> = None; // (side_idx, keep_edge, adj_face)
    for &ke_id in keep_edges {
        if ke_id == edge_id {
            continue;
        }
        let ke_faces = index.faces_of_edge(ke_id);
        for side_idx in [0usize, 1usize] {
            let side_face = plan.sides[side_idx].face;
            if ke_faces.contains(&side_face)
                && let Some(&adj_face) = ke_faces.iter().find(|&&f| f != side_face)
            {
                let ke = body.edge(ke_id).ok_or(KernelError::Degenerate {
                    what: "keep-edge does not exist in body",
                })?;
                let ke_p0 = body.vertex(ke.vertices[0]).map(|v| v.point);
                let ke_p1 = body.vertex(ke.vertices[1]).map(|v| v.point);
                if let (Some(kp0), Some(kp1)) = (ke_p0, ke_p1) {
                    let ke_mid = kp0.midpoint(kp1);
                    let edge_mid = plan.points[0].midpoint(plan.points[1]);
                    let dist_to_ke = (ke_mid - edge_mid).dot(plan.sides[side_idx].inward);
                    if dist_to_ke > 0.0 && plan.setbacks[side_idx] >= dist_to_ke - tol.linear {
                        overflow_target = Some((side_idx, ke_id, adj_face));
                        break;
                    }
                }
            }
        }
        if overflow_target.is_some() {
            break;
        }
    }

    let Some((over_side, keep_edge_id, adj_face_id)) = overflow_target else {
        let edge_mid = plan.points[0].midpoint(plan.points[1]);
        for side_idx in [0usize, 1usize] {
            let sf_id = plan.sides[side_idx].face;
            if let Some(sf) = find_face(body, sf_id) {
                let span = face_span_along_inward(body, sf, edge_mid, plan.sides[side_idx].inward);
                if span > tol.linear && plan.setbacks[side_idx] >= span - tol.linear {
                    return Err(KernelError::unsupported(
                        Capability::FilletFourEdges,
                        format!(
                            "blend setback overflows and absorbs Face({})",
                            sf_id.value()
                        ),
                    ));
                }
            }
        }
        // No keep-edge was overflowed: standard fillet applies cleanly.
        return fillet_edges(body, edges, radius, tol);
    };

    let keep_side_face_id = plan.sides[over_side].face;
    let other_side_face_id = plan.sides[1 - over_side].face;
    let keep_side_face = find_face(body, keep_side_face_id).ok_or(KernelError::Degenerate {
        what: "missing keep-side face",
    })?;
    let other_face = find_face(body, other_side_face_id).ok_or(KernelError::Degenerate {
        what: "missing opposite support face",
    })?;
    let adj_face = find_face(body, adj_face_id).ok_or(KernelError::Degenerate {
        what: "missing keep-edge adjacent face",
    })?;

    let other_rail_0 =
        plan.points[0] + plan.sides[1 - over_side].inward * plan.setbacks[1 - over_side];
    let other_rail_1 =
        plan.points[1] + plan.sides[1 - over_side].inward * plan.setbacks[1 - over_side];
    let cyl_axis = plan.direction;
    let cyl_surf = SurfaceDef::cylinder(centre, cyl_axis, radius);

    match mode {
        OverflowMode::TrimAtKeepEdge => {
            // Season I: intersect the blend ribbon with `adj_face` via `PartingContext` (`ssi`)
            // and trim the ribbon at the parting curve without rolling past `keep_edge`.
            let ctx = parting::PartingContext::default();
            let edge_len = plan.points[0].distance(plan.points[1]);
            let ribbon = parting::EdgeRibbon {
                edge: edge_id,
                faces: [other_side_face_id, keep_side_face_id],
                surface: cyl_surf.clone(),
                domain: Domain::new(0.0, TAU, -edge_len * 0.25, edge_len * 1.25),
                sense: if plan.convex {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
                spine_ends: plan.points,
            };
            let splits = ctx.part_against_face(body, &ribbon, adj_face_id, tol)?;
            if splits.is_empty() {
                return Err(KernelError::unsupported(
                    Capability::FilletFourEdges,
                    format!(
                        "blend setback overflows and absorbs Face({})",
                        keep_side_face_id.value()
                    ),
                ));
            }
            // Pick the parting branch closest to `keep_edge`
            let ke = body.edge(keep_edge_id).ok_or(KernelError::Degenerate {
                what: "missing keep-edge",
            })?;
            let ke_mid = body
                .vertex(ke.vertices[0])
                .and_then(|v0| Some(v0.point.midpoint(body.vertex(ke.vertices[1])?.point)))
                .unwrap_or(plan.points[0].midpoint(plan.points[1]));
            let best_split = splits
                .iter()
                .min_by(|a, b| {
                    a.curve_3d
                        .point_at(0.5)
                        .distance(ke_mid)
                        .total_cmp(&b.curve_3d.point_at(0.5).distance(ke_mid))
                })
                .expect("non-empty splits");

            let mut adj_p0 = best_split.curve_3d.point_at(0.0);
            let mut adj_p1 = best_split.curve_3d.point_at(1.0);
            if adj_p1.distance(plan.points[0]) < adj_p0.distance(plan.points[0]) {
                std::mem::swap(&mut adj_p0, &mut adj_p1);
            }
            if let Some(d_p) = (adj_p1 - adj_p0).normalized() {
                let denom = d_p.dot(plan.direction);
                if denom.abs() > 1e-9 {
                    let t0 = (plan.points[0] - adj_p0).dot(plan.direction) / denom;
                    let t1 = (plan.points[1] - adj_p0).dot(plan.direction) / denom;
                    let base = adj_p0;
                    adj_p0 = base + d_p * t0;
                    adj_p1 = base + d_p * t1;
                }
            }
            let parting_curve = line_between(adj_p0, adj_p1);

            let mut sink = Sink {
                builder: Builder::starting_at(first_free_id(body)).journalled(),
                tolerance: tol,
                vertices: body.vertices.clone(),
                edges: body.edges.clone(),
                curves: body.curves.clone(),
                surfaces: body.surfaces.clone(),
            };
            let v_o0 = sink.vertex_at(other_rail_0);
            let v_o1 = sink.vertex_at(other_rail_1);
            let v_a0 = sink.vertex_at(adj_p0);
            let v_a1 = sink.vertex_at(adj_p1);
            let e_rail_other =
                sink.push_edge(line_between(other_rail_0, other_rail_1), [v_o0, v_o1]);
            let e_parting = sink.push_edge(parting_curve, [v_a0, v_a1]);

            let c_0 = centre;
            let c_1 = centre + (plan.points[1] - plan.points[0]);
            let arc0 = arc_between(c_0, cyl_axis, radius, other_rail_0, adj_p0)
                .ok_or_else(|| refuse("SeasonI end arc 0 failed"))?;
            let arc1 = arc_between(c_1, cyl_axis, radius, other_rail_1, adj_p1)
                .ok_or_else(|| refuse("SeasonI end arc 1 failed"))?;
            let e_arc0 = sink.push_edge(arc0, [v_o0, v_a0]);
            let e_arc1 = sink.push_edge(arc1, [v_o1, v_a1]);

            // Rewire end edges on `other_face` and `adj_face`
            let ke_v0 = ke.vertices[0];
            let ke_v1 = ke.vertices[1];
            let (ke_start, ke_end) = if body.vertex(ke_v0).is_some_and(|v| {
                v.point.distance(plan.points[0]) <= v.point.distance(plan.points[1])
            }) {
                (ke_v0, ke_v1)
            } else {
                (ke_v1, ke_v0)
            };
            let (ed_start, ed_end) = if body
                .vertex(plan.ends[0])
                .is_some_and(|v| v.point.distance(plan.points[0]) <= tol.linear * 16.0)
            {
                (plan.ends[0], plan.ends[1])
            } else {
                (plan.ends[1], plan.ends[0])
            };
            for e in &mut sink.edges {
                if e.id == edge_id
                    || e.id == keep_edge_id
                    || e.id == e_rail_other
                    || e.id == e_parting
                {
                    continue;
                }
                let mut changed = false;
                for v in &mut e.vertices {
                    if *v == ed_start {
                        *v = v_o0;
                        changed = true;
                    } else if *v == ed_end {
                        *v = v_o1;
                        changed = true;
                    } else if *v == ke_start {
                        *v = v_a0;
                        changed = true;
                    } else if *v == ke_end {
                        *v = v_a1;
                        changed = true;
                    }
                }
                if changed {
                    let p0 = sink
                        .vertices
                        .iter()
                        .find(|v| v.id == e.vertices[0])
                        .map_or(other_rail_0, |v| v.point);
                    let p1 = sink
                        .vertices
                        .iter()
                        .find(|v| v.id == e.vertices[1])
                        .map_or(other_rail_1, |v| v.point);
                    let cref = CurveRef(sink.curves.len());
                    sink.curves.push(line_between(p0, p1));
                    e.curve = cref;
                }
            }

            let replace_e = |f: &Face, old_e: EntityId, new_e: EntityId, flip: bool| -> Face {
                let mut out = f.clone();
                for l in &mut out.loops {
                    for c in &mut l.coedges {
                        if c.edge == old_e {
                            c.edge = new_e;
                            if flip {
                                c.sense = c.sense.flipped();
                            }
                        }
                        c.pcurve = None;
                    }
                }
                out
            };
            let flip_other = body
                .edge(edge_id)
                .is_some_and(|e| e.vertices[0] != ed_start);
            let flip_adj = ke.vertices[0] != ke_start;
            let new_other = replace_e(other_face, edge_id, e_rail_other, flip_other);
            let new_adj = replace_e(adj_face, keep_edge_id, e_parting, flip_adj);
            let ro_sense = new_other
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .find(|c| c.edge == e_rail_other)
                .map_or(Sense::Forward, |c| c.sense.flipped());
            let ra_sense = new_adj
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .find(|c| c.edge == e_parting)
                .map_or(Sense::Reversed, |c| c.sense.flipped());

            let cyl_ref = sink.push_surface(cyl_surf);
            let rib_face = Face {
                id: sink.builder.id(),
                surface: cyl_ref,
                sense: if plan.convex {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
                loops: vec![Loop {
                    coedges: vec![
                        Coedge {
                            edge: e_rail_other,
                            sense: ro_sense,
                            pcurve: None,
                        },
                        Coedge {
                            edge: if ro_sense == Sense::Forward {
                                e_arc1
                            } else {
                                e_arc0
                            },
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e_parting,
                            sense: ra_sense,
                            pcurve: None,
                        },
                        Coedge {
                            edge: if ro_sense == Sense::Forward {
                                e_arc0
                            } else {
                                e_arc1
                            },
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                    split: None,
                    internal: false,
                }],
                domain: None,
                tolerance: tol,
            };

            let consumed_other_edges: Vec<EntityId> = keep_side_face
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .map(|c| c.edge)
                .filter(|&eid| eid != edge_id && eid != keep_edge_id)
                .collect();

            let mut occupants = Vec::with_capacity(body.shells.len());
            let mut rib_shell = 0usize;
            for (s_idx, shell) in body.shells.iter().enumerate() {
                let mut faces_out = Vec::with_capacity(shell.faces.len());
                for f in &shell.faces {
                    if f.id == keep_side_face_id {
                        rib_shell = s_idx;
                        continue;
                    } else if f.id == other_side_face_id {
                        faces_out.push(new_other.clone());
                    } else if f.id == adj_face_id {
                        faces_out.push(new_adj.clone());
                    } else {
                        let mut f_cloned = f.clone();
                        for &old_e in &consumed_other_edges {
                            if let Some(edge_obj) = sink.edges.iter().find(|e| e.id == old_e) {
                                let [ev0, ev1] = edge_obj.vertices;
                                let target = if (ev0 == v_o0 && ev1 == v_a0)
                                    || (ev0 == v_a0 && ev1 == v_o0)
                                {
                                    Some((e_arc0, ev0 == v_a0))
                                } else if (ev0 == v_o1 && ev1 == v_a1)
                                    || (ev0 == v_a1 && ev1 == v_o1)
                                {
                                    Some((e_arc1, ev0 == v_a1))
                                } else {
                                    None
                                };
                                if let Some((arc_e, flip)) = target {
                                    for l in &mut f_cloned.loops {
                                        for c in &mut l.coedges {
                                            if c.edge == old_e {
                                                c.edge = arc_e;
                                                if flip {
                                                    c.sense = c.sense.flipped();
                                                }
                                                c.pcurve = None;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        for l in &mut f_cloned.loops {
                            for c in &mut l.coedges {
                                c.pcurve = None;
                            }
                        }
                        ensure_face_pcurves(&sink, &mut f_cloned, tolerance);
                        faces_out.push(f_cloned);
                    }
                }
                occupants.push(faces_out);
            }
            if let Some(shell) = occupants.get_mut(rib_shell) {
                shell.push(rib_face);
            }

            let mut gone = Vec::new();
            let live: BTreeSet<u64> = occupants
                .iter()
                .flatten()
                .flat_map(|f| f.loops.iter())
                .flat_map(|l| l.coedges.iter())
                .map(|c| c.edge.value())
                .collect();
            sink.edges.retain(|e| {
                if live.contains(&e.id.value()) {
                    true
                } else {
                    gone.push(e.id);
                    false
                }
            });
            let live_v: BTreeSet<u64> = sink
                .edges
                .iter()
                .flat_map(|e| e.vertices.into_iter())
                .map(|v| v.value())
                .collect();
            sink.vertices.retain(|v| live_v.contains(&v.id.value()));
            let mut journal = sink.builder.take_journal().unwrap_or_default();
            journal.deleted(keep_side_face_id);
            for e in gone {
                journal.deleted(e);
            }
            let body_id = sink.builder.id();
            let mut out = Body {
                id: body_id,
                kind: BodyKind::Solid,
                sweep: None,
                shells: occupants.into_iter().map(|faces| Shell { faces }).collect(),
                edges: sink.edges,
                vertices: sink.vertices,
                surfaces: sink.surfaces,
                curves: sink.curves,
                tolerance: tol,
            };
            wind_outward(&mut out);
            crate::pcurve::fill_pcurves(&mut out);
            crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
                check: error.check(),
            })?;
            Ok(BlendResult { body: out, journal })
        }
        OverflowMode::RollOverKeepEdge => {
            // Season II: roll the blend across `keep_edge` onto `adj_face` as a multi-face
            // tangent ribbon bridging `other_face` -> `adj_face`.
            let ke = body.edge(keep_edge_id).ok_or(KernelError::Degenerate {
                what: "missing keep-edge",
            })?;
            let ke_mid = body
                .vertex(ke.vertices[0])
                .and_then(|v0| Some(v0.point.midpoint(body.vertex(ke.vertices[1])?.point)))
                .unwrap_or_else(|| plan.points[0].midpoint(plan.points[1]));
            let ke_dir = body
                .vertex(ke.vertices[0])
                .and_then(|v0| (body.vertex(ke.vertices[1])?.point - v0.point).normalized())
                .unwrap_or(plan.direction);
            let adj_absorbed =
                if let Some(SurfaceDef::Plane { normal, .. }) = body.surface(adj_face.surface) {
                    let adj_out = if adj_face.sense == Sense::Forward {
                        *normal
                    } else {
                        *normal * -1.0
                    }
                    .normalized()
                    .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                    if let Some(adj_in) =
                        inward_of(body, adj_face, adj_out, ke_dir, ke_mid, ke_mid + ke_dir)
                    {
                        let adj_span = face_span_along_inward(body, adj_face, ke_mid, adj_in);
                        adj_span > tol.linear && radius >= adj_span - tol.linear
                    } else {
                        false
                    }
                } else {
                    false
                };
            if adj_absorbed {
                return Err(KernelError::unsupported(
                    Capability::FilletFourEdges,
                    format!(
                        "blend setback overflows and absorbs Face({})",
                        adj_face_id.value()
                    ),
                ));
            }
            match fillet_tritangent(
                body,
                other_side_face_id,
                adj_face_id,
                keep_side_face_id,
                tol,
            ) {
                Ok(tritangent) => {
                    let has_degenerate_edge = tritangent.body.edges.iter().any(|e| {
                        let (Some(p0), Some(p1)) = (
                            tritangent.body.vertex(e.vertices[0]).map(|v| v.point),
                            tritangent.body.vertex(e.vertices[1]).map(|v| v.point),
                        ) else {
                            return false;
                        };
                        e.vertices[0] != e.vertices[1] && p0.distance(p1) <= tol.linear
                    });
                    if has_degenerate_edge {
                        Err(KernelError::unsupported(
                            Capability::FilletFourEdges,
                            format!(
                                "blend setback overflows and absorbs Face({})",
                                adj_face_id.value()
                            ),
                        ))
                    } else {
                        Ok(tritangent)
                    }
                }
                Err(_) => Err(KernelError::unsupported(
                    Capability::FilletFourEdges,
                    format!(
                        "blend setback overflows and absorbs Face({})",
                        adj_face_id.value()
                    ),
                )),
            }
        }
    }
}

fn face_span_along_inward(body: &Body, face: &Face, edge_mid: Point3, inward: Vector3) -> f64 {
    let mut max_proj = 0.0f64;
    for l in &face.loops {
        for c in &l.coedges {
            if let Some(e) = body.edge(c.edge) {
                for vid in e.vertices {
                    if let Some(v) = body.vertex(vid) {
                        let proj = (v.point - edge_mid).dot(inward);
                        if proj > max_proj {
                            max_proj = proj;
                        }
                    }
                }
            }
        }
    }
    max_proj
}

/// The edges a blend of `seed_edge` would run into, as one chain in walk order.
///
/// Two edges continue one another at a shared vertex when the tangent each states there is the same
/// to `angle_tolerance` radians — a straight run, or the tangent junction between a line and an arc.
/// The walk is deterministic: the body's own edge order decides which neighbour is taken when more
/// than one qualifies. A closed edge is its own chain and comes back alone.
pub fn propagate_tangent_chain(
    body: &Body,
    seed_edge: EntityId,
    angle_tolerance: f64,
) -> Vec<EntityId> {
    let Some(seed) = body.edge(seed_edge) else {
        return Vec::new();
    };
    // A tolerance wider than a half turn would wrap `cos()` back round and turn the widest chain
    // into the narrowest: clamped, "anything goes" is exactly what a half turn means.
    let tolerance = if angle_tolerance.is_finite() {
        angle_tolerance.clamp(0.0, std::f64::consts::PI)
    } else {
        0.0
    };
    if seed.vertices[0] == seed.vertices[1] {
        return vec![seed_edge];
    }
    let index = body.index();
    let mut seen: BTreeSet<EntityId> = BTreeSet::from([seed_edge]);
    let mut forward: Vec<EntityId> = Vec::new();
    let mut backward: Vec<EntityId> = Vec::new();
    for (end, into) in [
        (seed.vertices[1], &mut forward),
        (seed.vertices[0], &mut backward),
    ] {
        let mut previous = seed_edge;
        let mut at = end;
        while let Some(next) = continuing(body, &index, previous, at, tolerance) {
            // A closed loop comes back to the seed, and a walk that met its other half has closed
            // the run: either way the chain is complete rather than doubled.
            if !seen.insert(next) {
                break;
            }
            into.push(next);
            previous = next;
            let Some(edge) = body.edge(next) else {
                break;
            };
            if edge.vertices[0] == edge.vertices[1] {
                break;
            }
            at = if edge.vertices[0] == at {
                edge.vertices[1]
            } else {
                edge.vertices[0]
            };
        }
    }
    backward.reverse();
    backward.push(seed_edge);
    backward.extend(forward);
    backward
}

/// The edge that continues `previous` at `vertex`, tangent to it.
fn continuing(
    body: &Body,
    index: &BodyIndex,
    previous: EntityId,
    vertex: EntityId,
    tolerance: f64,
) -> Option<EntityId> {
    let arriving = tangent_away(body, previous, vertex)? * -1.0;
    let mut best: Option<(f64, EntityId)> = None;
    for &candidate in index.edges_of_vertex(vertex) {
        if candidate == previous {
            continue;
        }
        let Some(leaving) = tangent_away(body, candidate, vertex) else {
            continue;
        };
        let cosine = arriving.dot(leaving).clamp(-1.0, 1.0);
        if cosine >= tolerance.cos() && best.is_none_or(|(found, _)| cosine > found) {
            best = Some((cosine, candidate));
        }
    }
    best.map(|(_, edge)| edge)
}

/// The unit tangent of `edge` at `vertex`, pointing away from the vertex along the edge.
///
/// A line, an arc and an ellipse answer in closed form, so a tangent junction between two of them is
/// compared at the precision the geometry states and not at the precision of a chord. A spline or a
/// seam edge falls back to a chord, and its tangent is then only as good as the step it is read at.
fn tangent_away(body: &Body, edge: EntityId, vertex: EntityId) -> Option<Vector3> {
    let edge = body.edge(edge)?;
    let curve = body.curve(edge.curve)?;
    let closed = edge.vertices[0] == edge.vertices[1];
    let forward = edge.vertices[0] == vertex;
    let at: f64 = if forward { 0.0 } else { 1.0 };
    let along = match curve {
        CurveDef::Line { direction, .. } => *direction,
        CurveDef::Circle {
            normal,
            radius,
            start,
            span,
            ..
        } => {
            let (u, v) = CurveDef::basis(*normal);
            let angle = start + span * at;
            let (sin, cos) = angle.sin_cos();
            (u * -sin + v * cos) * (span * radius).signum()
        }
        CurveDef::Ellipse {
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
            ..
        } => {
            let y_axis = normal.cross(*x_axis);
            let angle = start + span * at;
            let (sin, cos) = angle.sin_cos();
            (*x_axis * (-sin * major) + y_axis * (cos * minor)) * span.signum()
        }
        CurveDef::Nurbs(nurbs) => {
            let [low, high] = nurbs.domain();
            let u = if forward { low } else { high };
            let d1 = crate::nurbs_ops::evaluate_curve_d2(nurbs, u).d1;
            if d1.dot(d1) > 1e-24 {
                d1
            } else {
                let span = (high - low).abs().max(1e-9);
                let eps = span * 1e-5;
                let u_in = if forward { low + eps } else { high - eps };
                let d1_in = crate::nurbs_ops::evaluate_curve_d2(nurbs, u_in).d1;
                if d1_in.dot(d1_in) > 1e-24 {
                    d1_in
                } else {
                    let step = 1e-4;
                    let low_t = (at - step).max(0.0);
                    let high_t = (at + step).min(1.0);
                    curve.point_at(high_t) - curve.point_at(low_t)
                }
            }
        }
        _ => {
            let step = 1e-4;
            let low = (at - step).max(0.0);
            let high = (at + step).min(1.0);
            curve.point_at(high) - curve.point_at(low)
        }
    };
    let along = along.normalized()?;
    Some(if closed || forward {
        along
    } else {
        along * -1.0
    })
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
    let index = body.index();
    let is_analytic_rim_pair = |id: EntityId| -> bool {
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

/// A tolerance every new entity may state: the caller's, widened to every tolerance the body
/// already states so the order `tol(vertex) >= tol(edge) >= tol(face)` holds against the faces a
/// blend keeps.
fn stated(body: &Body, tolerance: Tolerance) -> Tolerance {
    let mut linear = tolerance.linear.max(body.tolerance.linear);
    let mut angular = tolerance.angular.max(body.tolerance.angular);
    let mut resolution = tolerance.resolution.max(body.tolerance.resolution);
    let mut take = |other: Tolerance| {
        linear = linear.max(other.linear);
        angular = angular.max(other.angular);
        resolution = resolution.max(other.resolution);
    };
    for vertex in &body.vertices {
        take(vertex.tolerance);
    }
    for edge in &body.edges {
        take(edge.tolerance);
    }
    for shell in &body.shells {
        for face in &shell.faces {
            take(face.tolerance);
        }
    }
    if !linear.is_finite() || linear <= 0.0 {
        linear = 1e-7;
    }
    if !angular.is_finite() || angular <= 0.0 {
        angular = 1e-9;
    }
    if !resolution.is_finite() || resolution <= 0.0 {
        resolution = 1e-4;
    }
    Tolerance {
        linear,
        angular,
        resolution,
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

/// Every edge id and face id the body states, plus the one after the largest of them.
fn first_free_id(body: &Body) -> u64 {
    let mut next = body.id.value() + 1;
    for vertex in &body.vertices {
        next = next.max(vertex.id.value() + 1);
    }
    for edge in &body.edges {
        next = next.max(edge.id.value() + 1);
    }
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        next = next.max(face.id.value() + 1);
    }
    next
}

// ---------------------------------------------------------------------------------------------
// Independent `parting` pipeline: EdgeRibbon -> PartingContext -> Relimit & Sew.
// ---------------------------------------------------------------------------------------------

mod parting {
    use super::*;
    use crate::face_split::{FaceSplitError, FaceSplitResult, SplitCurve, split_face};
    use crate::ssi::{SsiOutcome, intersect_surfaces};
    use crate::surface_eval::SurfaceEval;
    use cadio_model::PCurve;

    /// A blend ribbon along one edge or face-pair rail, ready for parting against adjacent faces.
    #[allow(dead_code)]
    #[derive(Clone, Debug)]
    pub(super) struct EdgeRibbon {
        pub edge: EntityId,
        pub faces: [EntityId; 2],
        pub surface: SurfaceDef,
        pub domain: Domain,
        pub sense: Sense,
        pub spine_ends: [Point3; 2],
    }

    /// Context for intersecting blend ribbons against adjacent support and end faces.
    #[allow(dead_code)]
    #[derive(Clone, Debug)]
    pub(super) struct PartingContext {
        pub max_relimitation: usize,
    }

    impl Default for PartingContext {
        fn default() -> Self {
            Self {
                max_relimitation: 4,
            }
        }
    }

    impl PartingContext {
        /// Compute the parameter domain of `face` from its stated domain or boundary samples.
        pub(super) fn face_domain(body: &Body, face: &Face) -> Option<Domain> {
            if let Some(d) = face.domain {
                return Some(d);
            }
            let surface = body.surface(face.surface)?;
            let mut u0 = f64::INFINITY;
            let mut u1 = f64::NEG_INFINITY;
            let mut v0 = f64::INFINITY;
            let mut v1 = f64::NEG_INFINITY;
            let mut any = false;
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    let Some(edge) = body.edge(coedge.edge) else {
                        continue;
                    };
                    let Some(curve) = body.curve(edge.curve) else {
                        continue;
                    };
                    for step in 0..=8 {
                        let t = step as f64 / 8.0;
                        let pt = curve.point_at(t);
                        if let Some(proj) = surface.closest_point(pt, None, body.tolerance.linear) {
                            u0 = u0.min(proj.u);
                            u1 = u1.max(proj.u);
                            v0 = v0.min(proj.v);
                            v1 = v1.max(proj.v);
                            any = true;
                        }
                    }
                }
            }
            if !any || !u0.is_finite() || !v0.is_finite() {
                return None;
            }
            let du = (u1 - u0).abs().max(1e-3) * 0.05;
            let dv = (v1 - v0).abs().max(1e-3) * 0.05;
            Some(Domain::new(u0 - du, u1 + du, v0 - dv, v1 + dv))
        }

        /// Intersect `ribbon` with `target_face` via `ssi::intersect_surfaces` to extract
        /// exact 3D + UV parting curves on both the ribbon (`pcurve_a`) and target face (`pcurve_b`).
        #[allow(dead_code)]
        pub(super) fn part_against_face(
            &self,
            body: &Body,
            ribbon: &EdgeRibbon,
            target_face_id: EntityId,
            tolerance: Tolerance,
        ) -> Result<Vec<SplitCurve>, KernelError> {
            let target_face = find_face(body, target_face_id).ok_or(KernelError::Degenerate {
                what: "parting target face does not exist in body",
            })?;
            let target_surface =
                body.surface(target_face.surface)
                    .ok_or(KernelError::Degenerate {
                        what: "parting target face states no surface",
                    })?;
            let target_domain =
                Self::face_domain(body, target_face).ok_or(KernelError::Degenerate {
                    what: "parting target face states no parameter domain",
                })?;
            let outcome = intersect_surfaces(
                &ribbon.surface,
                ribbon.domain,
                target_surface,
                target_domain,
                tolerance,
            )
            .map_err(|err| {
                refuse(format!(
                    "parting intersection for Edge({}) against Face({}) failed: {err}",
                    ribbon.edge.value(),
                    target_face_id.value()
                ))
            })?;
            match outcome {
                SsiOutcome::Transverse { branches } => {
                    Ok(branches.iter().map(SplitCurve::from_ssi_b).collect())
                }
                SsiOutcome::Disjoint
                | SsiOutcome::Coincident { .. }
                | SsiOutcome::TangentPoint { .. }
                | SsiOutcome::TangentLine { .. } => Ok(Vec::new()),
            }
        }

        /// Project a 3D curve onto `surface` using `pcurve::curve_on` or `SurfaceEval::closest_point`.
        pub(super) fn project_curve_pcurve(
            surface: &SurfaceDef,
            domain: Option<Domain>,
            curve: &CurveDef,
            tolerance: Tolerance,
        ) -> Option<PCurve> {
            use crate::surface_eval::SurfaceEval;
            if let Some(pc) = crate::pcurve::curve_on(surface, curve) {
                return Some(pc);
            }
            let n = 128usize;
            let (mut pu, mut pv) = surface.period();
            let mut nurbs_u_range: Option<(f64, f64)> = None;
            let mut nurbs_v_range: Option<(f64, f64)> = None;
            if let SurfaceDef::Nurbs(nurbs) = surface {
                let ([u0, u1], [v0, v1]) = nurbs.domain();
                nurbs_u_range = Some((u0, u1));
                nurbs_v_range = Some((v0, v1));
                let vm = 0.5 * (v0 + v1);
                let um = 0.5 * (u0 + u1);
                if pu.is_none()
                    && surface
                        .eval(u0, vm)
                        .point
                        .distance(surface.eval(u1, vm).point)
                        <= 1e-5
                {
                    pu = Some(u1 - u0);
                }
                if pv.is_none()
                    && surface
                        .eval(um, v0)
                        .point
                        .distance(surface.eval(um, v1).point)
                        <= 1e-5
                {
                    pv = Some(v1 - v0);
                }
            }
            let mut pts_2d: Vec<Point2> = Vec::with_capacity(n + 1);
            for i in 0..=n {
                let t = i as f64 / n as f64;
                let p3 = curve.point_at(t);
                let proj = surface.closest_point(p3, domain, tolerance.linear * 0.01)?;
                let mut u = proj.u;
                let mut v = proj.v;
                if let Some(&prev) = pts_2d.last() {
                    if let Some(period_u) = pu {
                        while u - prev.x > 0.5 * period_u {
                            let cand = u - period_u;
                            if nurbs_u_range.is_some_and(|(u0, _)| cand < u0 - 1e-9) {
                                break;
                            }
                            u = cand;
                        }
                        while prev.x - u > 0.5 * period_u {
                            let cand = u + period_u;
                            if nurbs_u_range.is_some_and(|(_, u1)| cand > u1 + 1e-9) {
                                break;
                            }
                            u = cand;
                        }
                    }
                    if let Some(period_v) = pv {
                        while v - prev.y > 0.5 * period_v {
                            let cand = v - period_v;
                            if nurbs_v_range.is_some_and(|(v0, _)| cand < v0 - 1e-9) {
                                break;
                            }
                            v = cand;
                        }
                        while prev.y - v > 0.5 * period_v {
                            let cand = v + period_v;
                            if nurbs_v_range.is_some_and(|(_, v1)| cand > v1 + 1e-9) {
                                break;
                            }
                            v = cand;
                        }
                    }
                }
                pts_2d.push(Point2::new(u, v));
            }
            if pts_2d.len() >= 2 && nurbs_u_range.is_none() && nurbs_v_range.is_none() {
                if let Some(period_u) = pu {
                    let next_u = pts_2d[1].x;
                    while pts_2d[0].x - next_u > 0.5 * period_u {
                        pts_2d[0].x -= period_u;
                    }
                    while next_u - pts_2d[0].x > 0.5 * period_u {
                        pts_2d[0].x += period_u;
                    }
                }
                if let Some(period_v) = pv {
                    let next_v = pts_2d[1].y;
                    while pts_2d[0].y - next_v > 0.5 * period_v {
                        pts_2d[0].y -= period_v;
                    }
                    while next_v - pts_2d[0].y > 0.5 * period_v {
                        pts_2d[0].y += period_v;
                    }
                }
            }
            let spans = 96usize;
            let n_u = spans + 3;
            let eval_uv = |t: f64| -> Point3 {
                let s = (t.clamp(0.0, 1.0) * n as f64).min(n as f64);
                let idx = (s.floor() as usize).min(n - 1);
                let frac = s - idx as f64;
                let x = pts_2d[idx].x + (pts_2d[idx + 1].x - pts_2d[idx].x) * frac;
                let y = pts_2d[idx].y + (pts_2d[idx + 1].y - pts_2d[idx].y) * frac;
                Point3::new(x, y, 0.0)
            };
            let ctrl_3d = fit_uniform_cubic(eval_uv, spans).ok()?;
            let mut ctrl_2d: Vec<Point2> =
                ctrl_3d.into_iter().map(|p| Point2::new(p.x, p.y)).collect();
            if let (Some(&p0), Some(&pn)) = (pts_2d.first(), pts_2d.last()) {
                let snap = |mut p: Point2| -> Point2 {
                    if let Some(d) = domain {
                        let tol_uv = 1e-4;
                        if (p.x - d.u0).abs() <= tol_uv {
                            p.x = d.u0;
                        } else if (p.x - d.u1).abs() <= tol_uv {
                            p.x = d.u1;
                        }
                        if (p.y - d.v0).abs() <= tol_uv {
                            p.y = d.v0;
                        } else if (p.y - d.v1).abs() <= tol_uv {
                            p.y = d.v1;
                        }
                    }
                    p
                };
                ctrl_2d[0] = snap(p0);
                ctrl_2d[n_u - 1] = snap(pn);
            }
            let mut knots = Vec::with_capacity(n_u + 4);
            knots.extend(std::iter::repeat_n(0.0, 4));
            for i in 1..spans {
                knots.push(i as f64 / spans as f64);
            }
            knots.extend(std::iter::repeat_n(1.0, 4));
            let nurbs2 = cadio_model::NurbsCurve2::new(3, ctrl_2d, vec![1.0; n_u], knots).ok()?;
            Some(PCurve::Nurbs2(nurbs2))
        }

        /// Relimit `face_id` along `splits` using `face_split::split_face`.
        pub(super) fn relimit_face(
            &self,
            body: &Body,
            face_id: EntityId,
            splits: &[SplitCurve],
            tolerance: Tolerance,
        ) -> Result<FaceSplitResult, FaceSplitError> {
            split_face(body, face_id, splits, tolerance)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The plan: one selected straight edge, its two planes, and where its blend meets them.
// ---------------------------------------------------------------------------------------------

/// One plane beside a selected edge.
#[derive(Clone, Copy)]
struct Side {
    face: EntityId,
    /// The material's normal: the surface's own, turned round when the face says so.
    outward: Vector3,
    /// The unit direction in the face, square to the edge, pointing into the face.
    inward: Vector3,
}

/// A selected straight edge and the geometry its blend needs.
#[derive(Clone)]
struct Plan {
    edge: EntityId,
    ends: [EntityId; 2],
    points: [Point3; 2],
    direction: Vector3,
    sides: [Side; 2],
    convex: bool,
    /// How far each face is cut back from the edge (`sides[0]`, `sides[1]`).
    setbacks: [f64; 2],
    /// A point on the blend's own centre line above `points[0]`: the ball's centre for a fillet.
    centre: Option<Point3>,
}

impl Plan {
    fn side_of(&self, face: EntityId) -> Option<usize> {
        if self.sides[0].face == face {
            Some(0)
        } else if self.sides[1].face == face {
            Some(1)
        } else {
            None
        }
    }

    /// The blend's centre above any point of its edge: the centre line is parallel to the edge.
    fn centre_at(&self, end: Point3) -> Option<Point3> {
        self.centre.map(|centre| centre + (end - self.points[0]))
    }
}

fn plan_of(
    body: &Body,
    index: &BodyIndex,
    id: EntityId,
    shape: Shape,
    tolerance: Tolerance,
) -> Result<Plan, KernelError> {
    let edge = body.edge(id).ok_or(KernelError::Degenerate {
        what: "the blend names an edge this body does not have",
    })?;
    let Some(curve) = body.curve(edge.curve) else {
        return Err(refuse(
            "an edge that states no curve has no shape to blend along",
        ));
    };
    if !matches!(curve, CurveDef::Line { .. }) {
        return Err(refuse(
            "this build blends a straight edge or a circular rim; any other curve is outside it",
        ));
    }
    let [first, second] = edge.vertices;
    if first == second {
        return Err(refuse(
            "a closed edge has no end for a blend to run between",
        ));
    }
    let (Some(a), Some(b)) = (body.vertex(first), body.vertex(second)) else {
        return Err(refuse("the edge names a corner the body does not have"));
    };
    let reach = tolerance.linear;
    if curve.point_at(0.0).distance(a.point) > reach
        || curve.point_at(1.0).distance(b.point) > reach
    {
        return Err(refuse(
            "the edge's curve does not run between the corners its own topology names",
        ));
    }
    let length = a.point.distance(b.point);
    if !(length.is_finite() && length > reach) {
        return Err(refuse("an edge of no length has nothing to blend"));
    }
    let direction = (b.point - a.point)
        .normalized()
        .ok_or_else(|| refuse("the edge's two corners state no direction to run a blend along"))?;
    let faces = index.faces_of_edge(id);
    if faces.len() != 2 {
        return Err(refuse(format!(
            "a solid's edge Edge({}) is bounded by exactly two faces, and this one has {}",
            id.value(),
            faces.len()
        )));
    }
    let mut sides: Vec<Side> = Vec::with_capacity(2);
    for &face_id in faces {
        let face = find_face(body, face_id).ok_or(KernelError::Degenerate {
            what: "the edge names a face this body does not have",
        })?;
        let Some(SurfaceDef::Plane { normal, .. }) = body.surface(face.surface) else {
            return Err(refuse(
                "a blend against a curved face is outside this closure: it is built for two planes",
            ));
        };
        let outward = match face.sense {
            Sense::Forward => *normal,
            Sense::Reversed => *normal * -1.0,
        };
        let Some(outward) = outward.normalized() else {
            return Err(KernelError::Degenerate {
                what: "a face beside the blend states no normal",
            });
        };
        let Some(inward) = inward_of(body, face, outward, direction, a.point, b.point) else {
            return Err(refuse(
                "a face beside the blend states no direction into itself, which a blend needs",
            ));
        };
        sides.push(Side {
            face: face_id,
            outward,
            inward,
        });
    }
    // Sorted by face so two plans of one chain name their sides in the same order, which is what
    // makes their cross-sections one curve rather than two that look alike.
    if sides[1].face.value() < sides[0].face.value() {
        sides.swap(0, 1);
    }
    let convex = sides[0].inward.dot(sides[1].outward) < 0.0;
    let (setbacks, centre) = match shape {
        Shape::Chamfer(distance) => ([distance, distance], None),
        Shape::ChamferAsymmetric { face_a, d1, d2 } => {
            let pair = if let Some(fa) = face_a {
                if sides[0].face == fa {
                    [d1, d2]
                } else if sides[1].face == fa {
                    [d2, d1]
                } else {
                    return Err(refuse(format!(
                        "asymmetric chamfer reference Face({}) does not bound Edge({})",
                        fa.value(),
                        id.value()
                    )));
                }
            } else {
                [d1, d2]
            };
            (pair, None)
        }
        Shape::ChamferDistanceAngle {
            face_a,
            distance,
            angle_rad,
        } => {
            let phi = sides[0].inward.dot(sides[1].inward).clamp(-1.0, 1.0).acos();
            let remain = std::f64::consts::PI - phi - angle_rad;
            if remain <= 1e-6 || remain >= std::f64::consts::PI - 1e-6 {
                return Err(refuse(format!(
                    "distance-angle chamfer angle {angle_rad} is incompatible with dihedral angle \
                     {phi} on Edge({})",
                    id.value()
                )));
            }
            let d2 = distance * angle_rad.sin() / remain.sin();
            if !(d2.is_finite() && d2 > 0.0) {
                return Err(refuse(
                    "distance-angle chamfer produced non-positive second setback",
                ));
            }
            let pair = if let Some(fa) = face_a {
                if sides[0].face == fa {
                    [distance, d2]
                } else if sides[1].face == fa {
                    [d2, distance]
                } else {
                    return Err(refuse(format!(
                        "distance-angle chamfer reference Face({}) does not bound Edge({})",
                        fa.value(),
                        id.value()
                    )));
                }
            } else {
                [distance, d2]
            };
            (pair, None)
        }
        Shape::Fillet(radius) => {
            // The ball's centre stands `radius` from each face, on the material's side of a convex
            // edge and in the notch of a concave one: one sign of the same two equations.
            let sign = if convex { -1.0 } else { 1.0 };
            let u = sides[0].inward;
            let v = direction.cross(u);
            let (one, other) = (sides[0].outward, sides[1].outward);
            let matrix = [[one.dot(u), one.dot(v)], [other.dot(u), other.dot(v)]];
            let determinant = matrix[0][0] * matrix[1][1] - matrix[0][1] * matrix[1][0];
            if determinant.abs() <= 1e-12 {
                return Err(refuse(
                    "the two faces beside the edge are parallel, so there is no corner to blend",
                ));
            }
            let wanted = sign * radius;
            let alpha = (wanted * matrix[1][1] - matrix[0][1] * wanted) / determinant;
            let beta = (matrix[0][0] * wanted - wanted * matrix[1][0]) / determinant;
            let offset = u * alpha + v * beta;
            let distance = offset.length();
            let setback = distance * distance - radius * radius;
            if setback <= 0.0 {
                return Err(refuse(
                    "the radius does not fit the corner its two faces make",
                ));
            }
            let setback = setback.sqrt();
            ([setback, setback], Some(a.point + offset))
        }
    };
    if !(setbacks[0].is_finite()
        && setbacks[0] > 0.0
        && setbacks[1].is_finite()
        && setbacks[1] > 0.0)
    {
        return Err(refuse(
            "the setback is nothing, so there is no face left to trim",
        ));
    }
    Ok(Plan {
        edge: id,
        ends: [first, second],
        points: [a.point, b.point],
        direction,
        sides: [sides[0], sides[1]],
        convex,
        setbacks,
        centre,
    })
}

/// The unit direction inside `face` from the edge `from`-`to`, square to it.
///
/// The question is **local**: which side of the edge, right here, is the face? So the answer is
/// read by stepping off the edge's midpoint either way and asking the face's own boundary whether
/// the step landed inside it. Neither a loop's winding (the validator checks that a loop is a chain,
/// not which way round it runs) nor the face's furthest reach on either side of the edge's *line*
/// can answer it — a non-convex face may reach much further on the outer side of a given edge than
/// on its inner one.
fn inward_of(
    body: &Body,
    face: &Face,
    outward: Vector3,
    along: Vector3,
    from: Point3,
    to: Point3,
) -> Option<Vector3> {
    let perpendicular = outward.cross(along).normalized()?;
    let frame = frame_of(body, face.id)?;
    let middle = from.midpoint(to);
    let slack = body.tolerance.linear.max(1e-12);
    // The probe must stand clear of the band the inside test calls the boundary, and well inside the
    // face's own extent, or the two steps would give the same answer.
    let mut step = slack * 1024.0;
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for loop_ in &face.loops {
        for corner in crate::tessellate::ring_of_loop(body, loop_, body.tolerance) {
            let at = frame.to_2d(corner);
            low = [low[0].min(at.x), low[1].min(at.y)];
            high = [high[0].max(at.x), high[1].max(at.y)];
        }
    }
    if low[0].is_finite() && high[0].is_finite() {
        let extent = (high[0] - low[0]).hypot(high[1] - low[1]);
        if extent > 0.0 {
            step = step.min(extent * 1e-3).max(slack * 32.0);
        }
    }
    for attempt in 0..2 {
        let at = step * 8f64.powi(attempt);
        let inside = inside_face(body, face.id, frame, middle + perpendicular * at, slack);
        let outside = inside_face(body, face.id, frame, middle + perpendicular * -at, slack);
        match (inside, outside) {
            (true, false) => return Some(perpendicular),
            (false, true) => return Some(perpendicular * -1.0),
            _ => {}
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// How each end of a selected edge meets its neighbours.
// ---------------------------------------------------------------------------------------------

/// What an end of a selected edge runs into.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Knot {
    /// One selected edge: the blend stops and cuts the corner of the face the edge runs into.
    Terminal,
    /// One selected edge stopping mid-face at an unblended continuation vertex: closed by a setback cap.
    MidFaceCap,
    /// One selected edge stopping where a curved face meets one side face tangentially along a seam edge.
    TangentCap,
    /// Several selected edges with one cross-section: it serves every blend that ends there.
    Chain,
    /// Three selected edges between three planes: a patch closes the corner.
    Corner,
}

/// A non-planar third face at a straight edge's end vertex that continues one side plane smoothly (`G1`).
#[derive(Clone, Copy)]
struct TangentCap {
    /// Index (`0` or `1`) into `Plan::sides` of the side face that `far_face` is tangent to.
    tangent_side: usize,
    /// The curved face meeting `sides[tangent_side]` tangentially along `seam_edge`.
    far_face: EntityId,
    /// The straight seam edge shared by `sides[tangent_side]` and `far_face` at this vertex.
    seam_edge: EntityId,
}

/// The patch a three-or-more-edge corner is closed by.
#[derive(Clone)]
struct Corner {
    /// The sphere the corner is part of, for a fillet: its centre, its radius, and its outward sense.
    sphere: Option<(Point3, f64, Sense)>,
    /// The point the chamfer planes meet at, for a chamfer.
    apex: Option<Point3>,
    /// Whether this fillet corner is a mixed convex/concave setback patch (3 edges).
    mixed: bool,
    /// Whether this fillet corner is an `N >= 4`-edge G^1 NURBS setback patch.
    n_sided: bool,
}

/// Everything the rebuild reads, worked out once from the plans.
struct Model {
    knots: BTreeMap<EntityId, Knot>,
    corners: BTreeMap<EntityId, Corner>,
    /// Smooth-tangent third-face setback caps keyed by the shared end vertex.
    tangent_caps: BTreeMap<EntityId, TangentCap>,
    /// The point a face's boundary moves to at a vertex, keyed by `(face, vertex)`.
    anchors: BTreeMap<(u64, u64), Point3>,
    /// The plane frame of each face a blend edits.
    frames: BTreeMap<u64, Frame>,
    /// The faces a blend edits.
    affected: BTreeSet<u64>,
    /// The corners a blend retires.
    retired: BTreeSet<u64>,
}

fn model(
    body: &Body,
    index: &BodyIndex,
    plans: &[Plan],
    shape: Shape,
    tolerance: Tolerance,
) -> Result<Model, KernelError> {
    let mut ends: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
    for (position, plan) in plans.iter().enumerate() {
        for end in plan.ends {
            let list = ends.entry(end).or_default();
            if !list.contains(&position) {
                list.push(position);
            }
        }
    }
    // Every face touching a retired corner, read once in the body's own order.
    let mut touching: BTreeMap<u64, Vec<EntityId>> = BTreeMap::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    let Some(edge) = body.edge(coedge.edge) else {
                        continue;
                    };
                    for vertex in edge.vertices {
                        if !ends.contains_key(&vertex) {
                            continue;
                        }
                        let list = touching.entry(vertex.value()).or_default();
                        if !list.contains(&face.id) {
                            list.push(face.id);
                        }
                    }
                }
            }
        }
    }

    let reach = tolerance.linear;
    let mut knots: BTreeMap<EntityId, Knot> = BTreeMap::new();
    let mut corners: BTreeMap<EntityId, Corner> = BTreeMap::new();
    let mut tangent_caps: BTreeMap<EntityId, TangentCap> = BTreeMap::new();
    for (&vertex, at) in &ends {
        let Some(point) = body.vertex(vertex).map(|found| found.point) else {
            return Err(refuse("the edge names a corner the body does not have"));
        };
        let faces = touching.get(&vertex.value()).cloned().unwrap_or_default();
        let shared = bodies_of(plans, at, &faces);
        match at.len() {
            1 => {
                let (knot, tcap) =
                    terminal(body, index, &plans[at[0]], &faces, vertex, point, tolerance)?;
                knots.insert(vertex, knot);
                if let Some(cap) = tcap {
                    tangent_caps.insert(vertex, cap);
                }
            }
            2 => {
                one_cross_section(&plans[at[0]], &plans[at[1]], point, reach)?;
                knots.insert(vertex, Knot::Chain);
            }
            3 => {
                let corner = corner_of(body, plans, at, &shared, point, shape)?;
                knots.insert(vertex, Knot::Corner);
                corners.insert(vertex, corner);
            }
            n if n >= 4 => {
                let corner = corner_n_sided_of(body, plans, at, &shared, point, shape, tolerance)?;
                knots.insert(vertex, Knot::Corner);
                corners.insert(vertex, corner);
            }
            _ => {
                return Err(refuse("a corner with zero blended edges cannot be closed"));
            }
        }
    }

    let mut anchors: BTreeMap<(u64, u64), Point3> = BTreeMap::new();
    for (&vertex, at) in &ends {
        let Some(point) = body.vertex(vertex).map(|found| found.point) else {
            continue;
        };
        for &face in touching
            .get(&vertex.value())
            .cloned()
            .unwrap_or_default()
            .iter()
        {
            let carriers: Vec<usize> = at
                .iter()
                .copied()
                .filter(|plan| plans[*plan].side_of(face).is_some())
                .collect();
            let anchor = match carriers.len() {
                0 => continue,
                1 => {
                    let plan = &plans[carriers[0]];
                    let base = trim_point(plan, face, point);
                    if knots.get(&vertex) == Some(&Knot::Terminal) {
                        // Intersect the trim line `base + t * plan.direction` with the transverse end face `far`.
                        let far_id = touching.get(&vertex.value()).and_then(|list| {
                            list.iter().copied().find(|&f| plan.side_of(f).is_none())
                        });
                        if let Some(far_id) = far_id
                            && let Some(far_face) = find_face(body, far_id)
                            && let Some(SurfaceDef::Plane { origin, normal }) =
                                body.surface(far_face.surface)
                            && let Some(n) = normal.normalized()
                        {
                            let denom = plan.direction.dot(n);
                            if denom.abs() > 1e-9 {
                                let t = (*origin - base).dot(n) / denom;
                                base + plan.direction * t
                            } else {
                                base
                            }
                        } else {
                            base
                        }
                    } else {
                        base
                    }
                }
                _ => {
                    let first = trim_point(&plans[carriers[0]], face, point);
                    let second = trim_point(&plans[carriers[1]], face, point);
                    if first.distance(second) <= reach.max(point.distance(first) * 1e-12) {
                        first
                    } else {
                        let frame = frame_of(body, face).ok_or_else(|| {
                            refuse("a blend against a curved face is outside this closure")
                        })?;
                        // The two trim lines are parallel to their own edges, offset along the
                        // face; a corner's two trims meet where those two lines cross.
                        cross_in_frame(
                            frame,
                            first,
                            plans[carriers[0]].direction,
                            second,
                            plans[carriers[1]].direction,
                        )
                        .ok_or_else(|| {
                            refuse(
                                "two trims meet at a corner without crossing, so the patch that \
                                 closes them is outside this closure",
                            )
                        })?
                    }
                }
            };
            anchors.insert((face.value(), vertex.value()), anchor);
        }
    }

    let mut frames: BTreeMap<u64, Frame> = BTreeMap::new();
    let mut affected: BTreeSet<u64> = BTreeSet::new();
    for plan in plans {
        for side in plan.sides {
            affected.insert(side.face.value());
        }
        for end in plan.ends {
            for face in touching.get(&end.value()).cloned().unwrap_or_default() {
                if tangent_caps
                    .get(&end)
                    .is_some_and(|cap| cap.far_face == face)
                {
                    continue;
                }
                affected.insert(face.value());
            }
        }
    }
    for &face in &affected {
        match frame_of(body, EntityId::new(face)) {
            Some(frame) => {
                frames.insert(face, frame);
            }
            None => {
                return Err(refuse(
                    "a face a blend would trim is not a plane, which is outside this closure",
                ));
            }
        }
    }
    // Every trim has to land on the face it trims. A setback longer than the face is a blend that
    // would cut its own boundary in two, and the polygon it leaves is not the shape anybody asked
    // for — so it is refused here rather than built and measured.
    let slack = tolerance.linear * 16.0;
    for plan in plans {
        for side in plan.sides {
            let Some(frame) = frames.get(&side.face.value()).copied() else {
                continue;
            };
            for vertex in plan.ends {
                let Some(at) = anchors.get(&(side.face.value(), vertex.value())).copied() else {
                    continue;
                };
                if !inside_face(body, side.face, frame, at, slack) {
                    return Err(refuse(
                        "the setback is longer than the face it would trim, so the blend has nowhere to land",
                    ));
                }
            }
        }
    }
    for &vertex in ends.keys() {
        for &face in touching
            .get(&vertex.value())
            .cloned()
            .unwrap_or_default()
            .iter()
        {
            let Some(frame) = frames.get(&face.value()).copied() else {
                continue;
            };
            let Some(at) = anchors.get(&(face.value(), vertex.value())).copied() else {
                continue;
            };
            if !inside_face(body, face, frame, at, slack) {
                return Err(refuse(
                    "the setback is longer than the face it would trim, so the blend has nowhere to land",
                ));
            }
        }
    }
    let retired: BTreeSet<u64> = ends
        .keys()
        .filter(|v| !matches!(knots.get(v), Some(&Knot::MidFaceCap | &Knot::TangentCap)))
        .map(|vertex| vertex.value())
        .collect();
    Ok(Model {
        knots,
        corners,
        tangent_caps,
        anchors,
        frames,
        affected,
        retired,
    })
}

/// The distinct faces the plans at one corner stand between, in the body's own face order.
fn bodies_of(plans: &[Plan], at: &[usize], faces: &[EntityId]) -> Vec<EntityId> {
    let mut gathered: Vec<EntityId> = at
        .iter()
        .flat_map(|plan| plans[*plan].sides.iter().map(|side| side.face))
        .filter(|face| faces.contains(face))
        .collect();
    gathered.sort_by_key(|face| face.value());
    gathered.dedup();
    gathered
}

/// Whether `at` lies on `face`, on its boundary or inside it.
///
/// The ring is the face's own boundary sampled by the tessellator, so this asks the same question a
/// mesher asks, in the face's own parameter plane.
fn inside_face(body: &Body, face_id: EntityId, frame: Frame, at: Point3, slack: f64) -> bool {
    let Some(face) = find_face(body, face_id) else {
        return false;
    };
    let point = frame.to_2d(at);
    let mut bounded = false;
    for loop_ in &face.loops {
        let ring: Vec<Point2> = crate::tessellate::ring_of_loop(body, loop_, body.tolerance)
            .into_iter()
            .map(|corner| frame.to_2d(corner))
            .collect();
        if ring.len() < 3 {
            continue;
        }
        let held = inside_ring(&ring, point, slack);
        if loop_.internal {
            if held {
                return false;
            }
        } else if held {
            bounded = true;
        }
    }
    bounded
}

/// Whether a point is inside a ring or on its edge, by crossing number.
fn inside_ring(ring: &[Point2], at: Point2, slack: f64) -> bool {
    for index in 0..ring.len() {
        let (one, other) = (ring[index], ring[(index + 1) % ring.len()]);
        let along = Point2::new(other.x - one.x, other.y - one.y);
        let length = along.x * along.x + along.y * along.y;
        let offset = Point2::new(at.x - one.x, at.y - one.y);
        let t = if length <= 0.0 {
            0.0
        } else {
            ((offset.x * along.x + offset.y * along.y) / length).clamp(0.0, 1.0)
        };
        let nearest = Point2::new(one.x + along.x * t, one.y + along.y * t);
        if nearest.distance(at) <= slack {
            return true;
        }
    }
    let mut inside = false;
    for index in 0..ring.len() {
        let (one, other) = (ring[index], ring[(index + 1) % ring.len()]);
        if (one.y > at.y) != (other.y > at.y) {
            let crossing = one.x + (at.y - one.y) / (other.y - one.y) * (other.x - one.x);
            if crossing > at.x {
                inside = !inside;
            }
        }
    }
    inside
}

/// The point a face's trim moves a vertex to: `setback` along the face from the edge.
fn trim_point(plan: &Plan, face: EntityId, vertex: Point3) -> Point3 {
    let side = plan.side_of(face).unwrap_or(0);
    vertex + plan.sides[side].inward * plan.setbacks[side]
}

/// Where the line `first + s*direction` meets `second + t*other`, both inside one face's plane.
fn cross_in_frame(
    frame: Frame,
    first: Point3,
    direction: Vector3,
    second: Point3,
    other: Vector3,
) -> Option<Point3> {
    let a = frame.to_2d(first);
    let b = frame.to_2d(second);
    let u = frame.to_2d_direction(direction);
    let v = frame.to_2d_direction(other);
    let determinant = -u.x * v.y + v.x * u.y;
    if determinant.abs() <= 1e-12 {
        return None;
    }
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let s = (-dx * v.y + v.x * dy) / determinant;
    Some(first + direction * s)
}

/// A terminal end: a three-face corner with a transverse end face, a smooth-tangent curved third
/// face along a seam edge, or a mid-face vertex on a smooth edge where only the two side faces meet.
fn terminal(
    body: &Body,
    index: &BodyIndex,
    plan: &Plan,
    faces: &[EntityId],
    vertex: EntityId,
    point: Point3,
    tolerance: Tolerance,
) -> Result<(Knot, Option<TangentCap>), KernelError> {
    if faces.len() == 2 {
        // Mid-face termination: only the two side faces of `plan` meet at `vertex`.
        return Ok((Knot::MidFaceCap, None));
    }
    if faces.len() != 3 {
        return Err(refuse(format!(
            "a blend on Edge({}) stops at Vertex({}) where {} faces meet, which needs vertex \
             geometry this closure refuses",
            plan.edge.value(),
            vertex.value(),
            faces.len()
        )));
    }
    let mut far: Option<EntityId> = None;
    for &face in faces {
        if plan.side_of(face).is_some() {
            continue;
        }
        if far.is_some() {
            return Err(refuse(format!(
                "a blend on Edge({}) stops at Vertex({}) where more than three faces meet, which \
                 needs vertex geometry this closure refuses",
                plan.edge.value(),
                vertex.value()
            )));
        }
        far = Some(face);
    }
    let Some(far) = far else {
        return Err(refuse(format!(
            "a blend on Edge({}) stops at Vertex({}) with no face to cut back, so it has nowhere to end",
            plan.edge.value(),
            vertex.value()
        )));
    };
    let face = find_face(body, far).ok_or(KernelError::Degenerate {
        what: "the edge names a face this body does not have",
    })?;
    let Some(far_surf) = body.surface(face.surface) else {
        return Err(KernelError::Degenerate {
            what: "the face a blend ends against states no surface",
        });
    };
    let SurfaceDef::Plane { origin, normal } = far_surf else {
        if let Some(cap) = try_tangent_cap(
            body, index, plan, vertex, point, far, face, far_surf, tolerance,
        ) {
            return Ok((Knot::TangentCap, Some(cap)));
        }
        return Err(refuse(format!(
            "the face Face({}) that Edge({}) ends against at Vertex({}) is not a plane, which is \
             outside this closure",
            far.value(),
            plan.edge.value(),
            vertex.value()
        )));
    };
    let Some(normal) = normal.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the face a blend ends against states no normal",
        });
    };
    let dot = normal.dot(plan.direction);
    if dot.abs() <= 1e-6 {
        return Err(refuse(format!(
            "the face Face({}) that Edge({}) ends against at Vertex({}) is parallel to the edge \
             (singular vertex), so the blend cannot terminate there",
            far.value(),
            plan.edge.value(),
            vertex.value()
        )));
    }
    // Project trim points onto `far` along `plan.direction` (supports both square and oblique
    // transverse end faces).
    let base0 = point + plan.sides[0].inward * plan.setbacks[0];
    let t0 = (*origin - base0).dot(normal) / dot;
    let first = base0 + plan.direction * t0;
    let base1 = point + plan.sides[1].inward * plan.setbacks[1];
    let t1 = (*origin - base1).dot(normal) / dot;
    let second = base1 + plan.direction * t1;
    let slack = tolerance.linear.max(point.distance(first) * 1e-9);
    if (first - *origin).dot(normal).abs() > slack {
        return Err(refuse(format!(
            "the trim Edge({}) needs at Vertex({}) does not lie on Face({})",
            plan.edge.value(),
            vertex.value(),
            far.value()
        )));
    }
    if plan.convex {
        // A convex blend *cuts* the corner of the face it ends against, so the cross-section it cuts
        // is a run of that face's own boundary — and the material must not carry on past it, or the
        // blend stops in the middle of a face and needs a patch this closure does not build. A
        // concave blend is the other case: it *grows* that face, so its cross-section stands off it.
        let middle = match plan.centre_at(point) {
            Some(centre) => {
                let radius = base0.distance(centre);
                let chord = first.midpoint(second);
                let c_mid = centre + plan.direction * (0.5 * (t0 + t1));
                match (chord - c_mid).normalized() {
                    Some(outward) => {
                        let candidate = c_mid + outward * radius;
                        let tc = (*origin - candidate).dot(normal) / dot;
                        candidate + plan.direction * tc
                    }
                    None => chord,
                }
            }
            None => first.midpoint(second),
        };
        let holds = frame_of(body, far)
            .is_some_and(|frame| inside_face(body, far, frame, middle, tolerance.linear * 32.0));
        if !holds {
            return Err(refuse(format!(
                "a convex blend on Edge({}) ends at Vertex({}) where the material carries on past \
                 the face Face({}) the edge runs into, which needs a patch at that corner that this \
                 closure does not build",
                plan.edge.value(),
                vertex.value(),
                far.value()
            )));
        }
    }
    Ok((Knot::Terminal, None))
}

fn curve_is_straight(curve: &CurveDef, tolerance: Tolerance) -> bool {
    match curve {
        CurveDef::Line { .. } => true,
        CurveDef::Nurbs(nurbs) if nurbs.control.len() >= 2 => {
            let first = nurbs.control[0];
            let last = nurbs.control[nurbs.control.len() - 1];
            let line = line_between(first, last);
            let slack = tolerance.linear * 16.0;
            nurbs
                .control
                .iter()
                .all(|pt| crate::validate::distance_to_curve(&line, *pt) <= slack)
        }
        _ => false,
    }
}

/// Detect whether a non-planar third face `far` at `vertex` continues one side plane smoothly (`G1`)
/// along a straight seam edge while the other side continues past `vertex`.
#[allow(clippy::too_many_arguments)]
fn try_tangent_cap(
    body: &Body,
    index: &BodyIndex,
    plan: &Plan,
    vertex: EntityId,
    point: Point3,
    far: EntityId,
    far_face: &Face,
    far_surf: &SurfaceDef,
    tolerance: Tolerance,
) -> Option<TangentCap> {
    use crate::surface_eval::SurfaceEval;

    let proj_tol = tolerance.linear.max(1e-5);
    let proj = far_surf
        .closest_point(point, far_face.domain, proj_tol)
        .or_else(|| far_surf.closest_point(point, None, proj_tol))?;
    if proj.distance > proj_tol * 16.0 {
        return None;
    }
    let far_outward = outward_normal_at(far_surf, far_face.sense, proj.u, proj.v)?;
    let ang_tol = tolerance.angular.max(1e-4);
    if far_outward.dot(plan.direction).abs() > ang_tol {
        return None;
    }
    let tangent_side =
        (0..2).find(|&side| far_outward.dot(plan.sides[side].outward) >= 1.0 - ang_tol)?;
    let tangent_face = plan.sides[tangent_side].face;
    let other_face = plan.sides[1 - tangent_side].face;

    let mut seam_edge: Option<EntityId> = None;
    for &eid in index.edges_of_vertex(vertex) {
        if eid == plan.edge {
            continue;
        }
        let faces = index.faces_of_edge(eid);
        if faces.len() != 2 || !faces.contains(&tangent_face) || !faces.contains(&far) {
            continue;
        }
        let edge = body.edge(eid)?;
        if edge.vertices[0] == edge.vertices[1] {
            continue;
        }
        let other_v = if edge.vertices[0] == vertex {
            edge.vertices[1]
        } else if edge.vertices[1] == vertex {
            edge.vertices[0]
        } else {
            continue;
        };
        let other_pt = body.vertex(other_v)?.point;
        let curve = body.curve(edge.curve)?;
        if !curve_is_straight(curve, tolerance) {
            continue;
        }
        let dir = (other_pt - point).normalized()?;
        if dir.dot(plan.sides[tangent_side].inward) < 1.0 - ang_tol {
            continue;
        }
        if point.distance(other_pt) <= plan.setbacks[tangent_side] + tolerance.linear * 16.0 {
            return None;
        }
        seam_edge = Some(eid);
        break;
    }
    let seam_edge = seam_edge?;

    let away_dir = if vertex == plan.ends[0] {
        plan.direction * -1.0
    } else {
        plan.direction
    };
    let has_continuation = index.edges_of_vertex(vertex).iter().any(|&eid| {
        if eid == plan.edge || eid == seam_edge {
            return false;
        }
        let faces = index.faces_of_edge(eid);
        faces.len() == 2
            && faces.contains(&other_face)
            && faces.contains(&far)
            && tangent_away(body, eid, vertex).is_some_and(|t| t.dot(away_dir) >= 1.0 - ang_tol)
    });
    if !has_continuation {
        return None;
    }

    Some(TangentCap {
        tangent_side,
        far_face: far,
        seam_edge,
    })
}

/// A chain: the two plans at this vertex end on one and the same cross-section.
///
/// The two trims are compared as an **unordered pair of points**, not side by side: a plan's sides
/// are ordered by face identity, and two coplanar faces of one chain can bracket the face they share,
/// so the same cross-section may be named first by one plan and second by the other. What the chain
/// needs is that the two runs are the same two points, and that both edges turn the same way.
fn one_cross_section(
    one: &Plan,
    other: &Plan,
    point: Point3,
    reach: f64,
) -> Result<(), KernelError> {
    if one.convex != other.convex {
        return Err(refuse(
            "a blend that is convex on one edge and concave on the next is a chain this closure \
             does not build",
        ));
    }
    let mine = [
        trim_point(one, one.sides[0].face, point),
        trim_point(one, one.sides[1].face, point),
    ];
    let theirs = [
        trim_point(other, other.sides[0].face, point),
        trim_point(other, other.sides[1].face, point),
    ];
    let joined = |a: Point3, b: Point3| a.distance(b) <= reach.max(point.distance(a) * 1e-9);
    let same = (joined(mine[0], theirs[0]) && joined(mine[1], theirs[1]))
        || (joined(mine[0], theirs[1]) && joined(mine[1], theirs[0]));
    if !same {
        return Err(refuse(
            "two blends meet at a corner with different cross-sections, and the patch that joins \
             them is outside this closure",
        ));
    }
    Ok(())
}

/// A three-edge corner: three planes meeting at one vertex (orthogonal or oblique,
/// all-convex, all-concave, or mixed convex/concave).
fn corner_of(
    body: &Body,
    plans: &[Plan],
    at: &[usize],
    faces: &[EntityId],
    point: Point3,
    shape: Shape,
) -> Result<Corner, KernelError> {
    if faces.len() != 3 {
        return Err(refuse(
            "three blended edges meet at a corner that does not have three faces, which is \
             outside this closure",
        ));
    }
    let mut outwards: Vec<Vector3> = Vec::with_capacity(3);
    for &face in faces {
        let Some(found) = find_face(body, face) else {
            return Err(KernelError::Degenerate {
                what: "a blend names a face this body does not have",
            });
        };
        let Some(SurfaceDef::Plane { normal, .. }) = body.surface(found.surface) else {
            return Err(refuse(
                "a blend against a curved face is outside this closure",
            ));
        };
        let outward = match found.sense {
            Sense::Forward => *normal,
            Sense::Reversed => *normal * -1.0,
        };
        let Some(outward) = outward.normalized() else {
            return Err(KernelError::Degenerate {
                what: "a face beside the blend states no normal",
            });
        };
        outwards.push(outward);
    }
    let convex_count = at.iter().filter(|&&plan| plans[plan].convex).count();
    match shape {
        Shape::Fillet(radius) => {
            if convex_count == 3 || convex_count == 0 {
                let (sign, sense) = if convex_count == 3 {
                    (-1.0, Sense::Forward)
                } else {
                    (1.0, Sense::Reversed)
                };
                // Solve `outward_i . x = outward_i . point + sign * radius` for the rolling-ball
                // centre equidistant `∓ radius` from all three support planes (orthogonal or oblique).
                let rows = [
                    [
                        outwards[0].x,
                        outwards[0].y,
                        outwards[0].z,
                        outwards[0].dot(Vector3::from(point)) + sign * radius,
                    ],
                    [
                        outwards[1].x,
                        outwards[1].y,
                        outwards[1].z,
                        outwards[1].dot(Vector3::from(point)) + sign * radius,
                    ],
                    [
                        outwards[2].x,
                        outwards[2].y,
                        outwards[2].z,
                        outwards[2].dot(Vector3::from(point)) + sign * radius,
                    ],
                ];
                let centre = solve3(rows).ok_or_else(|| {
                    refuse(
                        "the three faces at a blended corner are linearly dependent (singular vertex), \
                         so no rolling-ball centre exists",
                    )
                })?;
                Ok(Corner {
                    sphere: Some((centre, radius, sense)),
                    apex: None,
                    mixed: false,
                    n_sided: false,
                })
            } else {
                // Mixed convex/concave 3-edge corner (2 convex + 1 concave or 1 convex + 2 concave):
                // verify the three planes meet at a non-singular vertex and mark for NURBS setback patch.
                let rows = [
                    [outwards[0].x, outwards[0].y, outwards[0].z, 0.0],
                    [outwards[1].x, outwards[1].y, outwards[1].z, 0.0],
                    [outwards[2].x, outwards[2].y, outwards[2].z, 0.0],
                ];
                if solve3(rows).is_none() {
                    return Err(refuse(
                        "the three faces at a mixed blended corner are linearly dependent (singular vertex)",
                    ));
                }
                Ok(Corner {
                    sphere: None,
                    apex: None,
                    mixed: true,
                    n_sided: false,
                })
            }
        }
        Shape::Chamfer(_)
        | Shape::ChamferAsymmetric { .. }
        | Shape::ChamferDistanceAngle { .. } => {
            // The point the three chamfer planes meet at: each holds one plan's two trim lines,
            // which run parallel to its own edge.
            let mut planes: [[f64; 4]; 3] = [[0.0; 4]; 3];
            for (row, &plan) in at.iter().enumerate() {
                let plan = &plans[plan];
                let one = plan.points[0] + plan.sides[0].inward * plan.setbacks[0];
                let other = plan.points[0] + plan.sides[1].inward * plan.setbacks[1];
                let Some(normal) = (other - one).cross(plan.direction).normalized() else {
                    return Err(refuse(
                        "a chamfer at a corner states no plane, so the corner has no setback face",
                    ));
                };
                planes[row] = [normal.x, normal.y, normal.z, normal.dot(Vector3::from(one))];
            }
            let apex = solve3(planes).ok_or_else(|| {
                refuse(
                    "the three chamfer planes at a corner do not meet in one point, so the corner \
                     patch is outside this closure",
                )
            })?;
            Ok(Corner {
                sphere: None,
                apex: Some(apex),
                mixed: false,
                n_sided: false,
            })
        }
    }
}

/// An `N >= 4`-edge corner: verify all `N` incident faces are planar and return an `n_sided` corner
/// (or a single `apex` for symmetric `N`-edge chamfers whose planes meet at one point).
fn corner_n_sided_of(
    body: &Body,
    plans: &[Plan],
    at: &[usize],
    faces: &[EntityId],
    _point: Point3,
    shape: Shape,
    tolerance: Tolerance,
) -> Result<Corner, KernelError> {
    if faces.len() < 4 {
        return Err(refuse(
            "an N-sided blended corner needs at least four planar faces meeting at the vertex",
        ));
    }
    for &face in faces {
        let Some(found) = find_face(body, face) else {
            return Err(KernelError::Degenerate {
                what: "a blend names a face this body does not have",
            });
        };
        if !matches!(body.surface(found.surface), Some(SurfaceDef::Plane { .. })) {
            return Err(refuse(
                "a blend against a curved face at an N-sided corner is outside this closure",
            ));
        }
    }
    if shape.is_chamfer() {
        let mut planes: Vec<[f64; 4]> = Vec::with_capacity(at.len());
        for &plan_idx in at {
            let plan = &plans[plan_idx];
            let one = plan.points[0] + plan.sides[0].inward * plan.setbacks[0];
            let other = plan.points[0] + plan.sides[1].inward * plan.setbacks[1];
            let Some(normal) = (other - one).cross(plan.direction).normalized() else {
                return Err(refuse(
                    "a chamfer at an N-sided corner states no plane, so the corner has no setback face",
                ));
            };
            planes.push([normal.x, normal.y, normal.z, normal.dot(Vector3::from(one))]);
        }
        let apex = solve3([planes[0], planes[1], planes[2]]).ok_or_else(|| {
            refuse("the chamfer planes at an N-sided corner do not meet at a common apex")
        })?;
        for row in &planes[3..] {
            let res = (row[0] * apex.x + row[1] * apex.y + row[2] * apex.z - row[3]).abs();
            if res > tolerance.linear * 64.0 {
                return Err(refuse(
                    "the chamfer planes at an N-sided corner do not meet at a single apex",
                ));
            }
        }
        return Ok(Corner {
            sphere: None,
            apex: Some(apex),
            mixed: false,
            n_sided: false,
        });
    }
    Ok(Corner {
        sphere: None,
        apex: None,
        mixed: false,
        n_sided: true,
    })
}

/// The point three planes `n . x = d` meet at.
fn solve3(mut rows: [[f64; 4]; 3]) -> Option<Point3> {
    for column in 0..3 {
        let pivot = (column..3).max_by(|one, other| {
            rows[*one][column]
                .abs()
                .total_cmp(&rows[*other][column].abs())
        })?;
        if rows[pivot][column].abs() <= 1e-12 {
            return None;
        }
        rows.swap(column, pivot);
        for row in 0..3 {
            if row == column {
                continue;
            }
            let factor = rows[row][column] / rows[column][column];
            let pivot_row = rows[column];
            for (cell, value) in rows[row].iter_mut().enumerate().skip(column) {
                *value -= factor * pivot_row[cell];
            }
        }
    }
    Some(Point3::new(
        rows[0][3] / rows[0][0],
        rows[1][3] / rows[1][1],
        rows[2][3] / rows[2][2],
    ))
}

/// Solve a 4x4 linear system `A x = b` via Gaussian elimination with partial pivoting.
fn solve4(mut rows: [[f64; 5]; 4]) -> Option<[f64; 4]> {
    for column in 0..4 {
        let pivot = (column..4).max_by(|one, other| {
            rows[*one][column]
                .abs()
                .total_cmp(&rows[*other][column].abs())
        })?;
        if rows[pivot][column].abs() <= 1e-12 {
            return None;
        }
        rows.swap(column, pivot);
        for row in 0..4 {
            if row == column {
                continue;
            }
            let factor = rows[row][column] / rows[column][column];
            let pivot_row = rows[column];
            for (cell, value) in rows[row].iter_mut().enumerate().skip(column) {
                *value -= factor * pivot_row[cell];
            }
        }
    }
    Some([
        rows[0][4] / rows[0][0],
        rows[1][4] / rows[1][1],
        rows[2][4] / rows[2][2],
        rows[3][4] / rows[3][3],
    ])
}

fn frame_of(body: &Body, face: EntityId) -> Option<Frame> {
    let found = find_face(body, face)?;
    let Some(SurfaceDef::Plane { origin, normal }) = body.surface(found.surface) else {
        return None;
    };
    Frame::of(*origin, *normal)
}

// ---------------------------------------------------------------------------------------------
// A face's own parameter plane, for the 2D questions its trims ask.
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Frame {
    origin: Point3,
    normal: Vector3,
    right: Vector3,
    up: Vector3,
}

impl Frame {
    fn of(origin: Point3, normal: Vector3) -> Option<Self> {
        let normal = normal.normalized()?;
        let (right, up) = CurveDef::basis(normal);
        Some(Self {
            origin,
            normal,
            right,
            up,
        })
    }

    fn to_2d(self, point: Point3) -> Point2 {
        let offset = point - self.origin;
        Point2::new(offset.dot(self.right), offset.dot(self.up))
    }

    fn to_2d_direction(self, direction: Vector3) -> Point2 {
        Point2::new(direction.dot(self.right), direction.dot(self.up))
    }

    fn height(self, point: Point3) -> f64 {
        (point - self.origin).dot(self.normal)
    }
}

// ---------------------------------------------------------------------------------------------
// The pieces a rebuilt boundary is made of.
// ---------------------------------------------------------------------------------------------

/// One new edge, named by the geometry that mints it, so two faces that share it share its id.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Piece {
    /// The line a face's boundary moves to, along one side of one selected edge.
    Trim { plan: u64, side: u8 },
    /// The curve a blend stops on, shared by every blend that ends at that vertex.
    Cross { vertex: u64 },
    /// The leg from a mid-face cap vertex `vertex` to the trim anchor on `side` (`0` or `1`).
    CapLeg { vertex: u64, side: u8 },
    /// The arc a three-edge fillet corner is bounded by, one per blend strip.
    CornerArc { plan: u64, vertex: u64 },
    /// The curve on a strip's cylinder bounding a mixed convex/concave 3-edge corner.
    MixedCornerCurve { plan: u64, vertex: u64 },
    /// One half of the split curve on a mixed convex/concave 3-edge corner (forming a 4-sided Coons patch).
    MixedCornerHalf { plan: u64, vertex: u64, half: u8 },
    /// The ray from a face's corner to the point three chamfer planes meet at.
    Ray { vertex: u64, face: u64 },
}

#[derive(Clone)]
struct PieceUse {
    edge: EntityId,
    ends: [EntityId; 2],
    /// The sense the faces that already carry this piece leave the next one.
    used: Option<Sense>,
}

/// The body being built: identities, entities, and the pieces already minted.
struct Sink {
    builder: Builder,
    tolerance: Tolerance,
    vertices: Vec<Vertex>,
    edges: Vec<Edge>,
    curves: Vec<CurveDef>,
    surfaces: Vec<SurfaceDef>,
}

impl Sink {
    fn vertex_at(&mut self, point: Point3) -> EntityId {
        let reach = self.tolerance.linear.max(1e-12);
        if let Some(found) = self
            .vertices
            .iter()
            .find(|vertex| vertex.point.distance(point) <= reach)
        {
            return found.id;
        }
        let id = self.builder.id();
        self.vertices.push(Vertex {
            id,
            point,
            tolerance: self.tolerance,
        });
        id
    }

    fn point_of(&self, id: EntityId) -> Option<Point3> {
        self.vertices
            .iter()
            .find(|vertex| vertex.id == id)
            .map(|vertex| vertex.point)
    }

    fn push_edge(&mut self, curve: CurveDef, ends: [EntityId; 2]) -> EntityId {
        let reference = CurveRef(self.curves.len());
        self.curves.push(curve);
        for vid in ends {
            if let Some(v) = self.vertices.iter_mut().find(|v| v.id == vid) {
                v.tolerance.linear = v.tolerance.linear.max(self.tolerance.linear);
                v.tolerance.angular = v.tolerance.angular.max(self.tolerance.angular);
                v.tolerance.resolution = v.tolerance.resolution.max(self.tolerance.resolution);
            }
        }
        let id = self.builder.id();
        self.edges.push(Edge {
            id,
            curve: reference,
            vertices: ends,
            tolerance: self.tolerance,
        });
        id
    }

    fn push_surface(&mut self, surface: SurfaceDef) -> SurfaceRef {
        let reference = SurfaceRef(self.surfaces.len());
        self.surfaces.push(surface);
        reference
    }
}

// ---------------------------------------------------------------------------------------------
// The rebuild.
// ---------------------------------------------------------------------------------------------

struct Cutter<'a> {
    body: &'a Body,
    index: BodyIndex,
    plans: &'a [Plan],
    model: &'a Model,
    plan_of_edge: BTreeMap<u64, usize>,
    shape: Shape,
    sink: Sink,
    pieces: BTreeMap<Piece, PieceUse>,
}

fn ruled(
    body: &Body,
    index: &BodyIndex,
    plans: &[Plan],
    shape: Shape,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let model = model(body, index, plans, shape, tolerance)?;
    let sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        // The corners a blend retires leave with the edges they ended; every other entity stays,
        // under its own identity, until a trim moves it.
        vertices: body
            .vertices
            .iter()
            .filter(|vertex| !model.retired.contains(&vertex.id.value()))
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|edge| !plans.iter().any(|plan| plan.edge == edge.id))
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };
    let mut plan_of_edge: BTreeMap<u64, usize> = BTreeMap::new();
    for (position, plan) in plans.iter().enumerate() {
        plan_of_edge.insert(plan.edge.value(), position);
    }
    let mut cutter = Cutter {
        body,
        index: index.clone(),
        plans,
        model: &model,
        plan_of_edge,
        shape,
        sink,
        pieces: BTreeMap::new(),
    };
    // A blend does not merge shells: a body that arrives as two closed shells leaves as two, and
    // each new face joins the shell it was cut from.
    let mut occupants: Vec<Vec<Face>> = vec![Vec::new(); body.shells.len()];
    let mut shell_of: BTreeMap<u64, usize> = BTreeMap::new();
    for (index, shell) in body.shells.iter().enumerate() {
        for face in &shell.faces {
            shell_of.insert(face.id.value(), index);
        }
    }
    for (index, shell) in body.shells.iter().enumerate() {
        let occupants = &mut occupants[index];
        for face in &shell.faces {
            if !model.affected.contains(&face.id.value()) {
                occupants.push(face.clone());
                continue;
            }
            let frame = *model.frames.get(&face.id.value()).ok_or_else(|| {
                refuse("a face a blend would trim is not a plane, which is outside this closure")
            })?;
            let limits: Vec<Loop> = face.loops.clone();
            let mut loops = Vec::with_capacity(limits.len());
            for limit in &limits {
                loops.push(cutter.rebuilt(frame, face.id, limit)?);
            }
            let domain = loop_domain(frame, &loops, &cutter.sink);
            occupants.push(Face {
                id: face.id,
                surface: face.surface,
                sense: face.sense,
                loops,
                domain,
                tolerance: face.tolerance,
            });
        }
    }
    if !model.tangent_caps.is_empty() {
        split_tangent_seam_faces(body, &mut occupants, &mut cutter, &model, tolerance)?;
    }
    for (position, plan) in plans.iter().enumerate() {
        let strip = cutter.strip(position, plan)?;
        let index = shell_of
            .get(&plan.sides[0].face.value())
            .copied()
            .unwrap_or(0);
        if let Some(shell) = occupants.get_mut(index) {
            shell.push(strip);
        }
    }
    let corners: Vec<(EntityId, Corner)> = model
        .corners
        .iter()
        .map(|(vertex, corner)| (*vertex, corner.clone()))
        .collect();
    for (vertex, corner) in &corners {
        let new_patches = cutter.patches(*vertex, corner)?;
        if new_patches.is_empty() {
            continue;
        }
        let index = plans
            .iter()
            .find(|plan| plan.ends.contains(vertex))
            .and_then(|plan| shell_of.get(&plan.sides[0].face.value()).copied())
            .unwrap_or(0);
        if let Some(shell) = occupants.get_mut(index) {
            shell.extend(new_patches);
        }
    }
    // Emit planar setback end-cap faces for any `Knot::MidFaceCap` / `Knot::TangentCap` vertices.
    let mid_caps: Vec<EntityId> = model
        .knots
        .iter()
        .filter_map(|(&v, &k)| matches!(k, Knot::MidFaceCap | Knot::TangentCap).then_some(v))
        .collect();
    for vertex in mid_caps {
        let cap = cutter.mid_face_cap(vertex)?;
        let index = plans
            .iter()
            .find(|plan| plan.ends.contains(&vertex))
            .and_then(|plan| shell_of.get(&plan.sides[0].face.value()).copied())
            .unwrap_or(0);
        if let Some(shell) = occupants.get_mut(index) {
            shell.push(cap);
        }
    }
    // An edge no rebuilt face states any more has left the body — a seam the trims retired, or a
    // side edge the setback collapsed — and the journal says so rather than leaving a record that
    // points at a corner which is no longer there.
    let mut gone: Vec<EntityId> = Vec::new();
    let live: BTreeSet<u64> = occupants
        .iter()
        .flatten()
        .flat_map(|face| face.loops.iter())
        .flat_map(|loop_| loop_.coedges.iter())
        .map(|coedge| coedge.edge.value())
        .collect();
    cutter.sink.edges.retain(|edge| {
        if live.contains(&edge.id.value()) {
            true
        } else {
            gone.push(edge.id);
            false
        }
    });
    let mut journal = cutter.sink.builder.take_journal().unwrap_or_default();
    for plan in plans {
        journal.deleted(plan.edge);
    }
    for edge in gone {
        journal.deleted(edge);
    }
    for (&vertex, &knot) in &model.knots {
        if !matches!(knot, Knot::MidFaceCap | Knot::TangentCap) {
            journal.deleted(vertex);
        }
    }
    let body_id = cutter.sink.builder.id();
    let mut out = Body {
        id: body_id,
        kind: BodyKind::Solid,
        // A blend rebuilds the boundary, so the body it produces was not swept: saying it was
        // would be a fact about a profile that no longer describes it.
        sweep: None,
        shells: occupants.into_iter().map(|faces| Shell { faces }).collect(),
        edges: cutter.sink.edges,
        vertices: cutter.sink.vertices,
        surfaces: cutter.sink.surfaces,
        curves: cutter.sink.curves,
        tolerance,
    };
    wind_outward(&mut out);
    crate::pcurve::fill_pcurves(&mut out);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(BlendResult { body: out, journal })
}

/// Make every loop run counter-clockwise seen from outside its face, the standard reading of a
/// boundary and the one `mass`'s spherical patch integral is written for.
///
/// The loops a body arrives with are not part of its contract — `validate` checks that a loop is a
/// chain, not which way round it runs, and the divergence integrals over a plane, a cylinder and a
/// torus do not read the winding at all. Over a **spherical** patch the winding is exactly the sign
/// of `∫ n dA`, and a patch wound the other way weighs its own ball's displacement with the wrong
/// sign. A blend rebuilds every loop it touches, so it states them all the standard way: one rule
/// for the whole body, decided from the faces that can answer.
fn wind_outward(body: &mut Body) {
    if !runs_clockwise(body) {
        return;
    }
    for shell in &mut body.shells {
        for face in &mut shell.faces {
            for loop_ in &mut face.loops {
                loop_.coedges.reverse();
                for coedge in &mut loop_.coedges {
                    coedge.sense = coedge.sense.flipped();
                }
            }
        }
    }
}

/// Whether this body's planar loops run the clock way seen from outside their own faces.
fn runs_clockwise(body: &Body) -> bool {
    for shell in &body.shells {
        for face in &shell.faces {
            let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) else {
                continue;
            };
            let Some(normal) = normal.normalized() else {
                continue;
            };
            let outward = match face.sense {
                Sense::Forward => normal,
                Sense::Reversed => normal * -1.0,
            };
            let Some(frame) = Frame::of(*origin, outward) else {
                continue;
            };
            let Some(loop_) = face.outer_loop() else {
                continue;
            };
            let mut twice_area = 0.0;
            let mut previous: Option<Point2> = None;
            let mut first: Option<Point2> = None;
            for coedge in &loop_.coedges {
                let Some(edge) = body.edge(coedge.edge) else {
                    continue;
                };
                let (start, _) = directed(edge, coedge.sense);
                let Some(point) = body.vertex(start).map(|found| found.point) else {
                    continue;
                };
                let at = frame.to_2d(point);
                if let Some(was) = previous {
                    twice_area += was.x * at.y - at.x * was.y;
                } else {
                    first = Some(at);
                }
                previous = Some(at);
            }
            if let (Some(was), Some(at)) = (previous, first) {
                twice_area += was.x * at.y - at.x * was.y;
            }
            if twice_area.abs() > 1e-12 {
                return twice_area < 0.0;
            }
        }
    }
    false
}

/// The parameter box a rebuilt plane face covers, from its own boundary's samples.
fn loop_domain(frame: Frame, loops: &[Loop], sink: &Sink) -> Option<Domain> {
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    let mut any = false;
    for loop_ in loops {
        for coedge in &loop_.coedges {
            let Some(edge) = sink.edges.iter().find(|edge| edge.id == coedge.edge) else {
                continue;
            };
            let Some(curve) = sink.curves.get(edge.curve.0) else {
                continue;
            };
            for step in 0..=8 {
                let at = step as f64 / 8.0;
                let at = match coedge.sense {
                    Sense::Forward => at,
                    Sense::Reversed => 1.0 - at,
                };
                let point = frame.to_2d(curve.point_at(at));
                for axis in 0..2 {
                    let value = if axis == 0 { point.x } else { point.y };
                    low[axis] = low[axis].min(value);
                    high[axis] = high[axis].max(value);
                }
                any = true;
            }
        }
    }
    if !any || !low[0].is_finite() || !high[0].is_finite() {
        return None;
    }
    Some(Domain::new(low[0], high[0], low[1], high[1]))
}

impl<'a> Cutter<'a> {
    /// One face's new boundary: every coedge kept (perhaps shortened), replaced by the trim its
    /// face states, or joined to the next by the cross-section a blend ends on.
    fn rebuilt(&mut self, frame: Frame, face: EntityId, limit: &Loop) -> Result<Loop, KernelError> {
        let count = limit.coedges.len();
        let mut coedges: Vec<Coedge> = Vec::with_capacity(count + 2);
        for step in 0..count {
            let (this, this_sense) = (limit.coedges[step].edge, limit.coedges[step].sense);
            let (next, next_sense) = (
                limit.coedges[(step + 1) % count].edge,
                limit.coedges[(step + 1) % count].sense,
            );
            let Some(edge) = self.body.edge(this) else {
                return Err(KernelError::Degenerate {
                    what: "a face's loop names an edge the body does not have",
                });
            };
            let (start, end) = directed(edge, this_sense);
            let new_start = self.endpoint(frame, face, this, start)?;
            let new_end = self.endpoint(frame, face, this, end)?;
            if self.plan_of_edge.contains_key(&this.value()) {
                if new_start != new_end {
                    let side = self.plans[self.plan_of_edge[&this.value()]]
                        .side_of(face)
                        .ok_or_else(|| {
                            refuse("a selected edge is used by a face that is not beside it")
                        })?;
                    let key = Piece::Trim {
                        plan: self.plan_of_edge[&this.value()] as u64,
                        side: side as u8,
                    };
                    let (edge, sense) = self.use_piece(key, new_start, new_end)?;
                    coedges.push(Coedge {
                        edge,
                        sense,
                        pcurve: None,
                    });
                }
            } else if (start == end && new_start == start && new_end == end) || new_start != new_end
            {
                if new_start != start || new_end != end {
                    self.shorten(this, this_sense, new_start, new_end)?;
                }
                coedges.push(Coedge {
                    edge: this,
                    sense: this_sense,
                    pcurve: None,
                });
            }
            let Some(next_edge) = self.body.edge(next) else {
                return Err(KernelError::Degenerate {
                    what: "a face's loop names an edge the body does not have",
                });
            };
            let (next_start, _) = directed(next_edge, next_sense);
            let next_new_start = self.endpoint(frame, face, next, next_start)?;
            if new_end != next_new_start {
                let key = if matches!(
                    self.model.knots.get(&end),
                    Some(&Knot::MidFaceCap | &Knot::TangentCap)
                ) {
                    let plan_idx = self.crossing(end)?;
                    let side = self.plans[plan_idx]
                        .side_of(face)
                        .ok_or_else(|| refuse("mid-face cap leg on non-side face"))?;
                    Piece::CapLeg {
                        vertex: end.value(),
                        side: side as u8,
                    }
                } else {
                    Piece::Cross {
                        vertex: end.value(),
                    }
                };
                self.piece(key)?;
                let (edge, sense) = self.use_piece(key, new_end, next_new_start)?;
                coedges.push(Coedge {
                    edge,
                    sense,
                    pcurve: None,
                });
            }
        }
        Ok(Loop {
            coedges,
            split: limit.split,
            internal: limit.internal,
        })
    }

    /// One kept edge, moved at `from` and `to`: the same identity, a shorter run.
    fn shorten(
        &mut self,
        edge: EntityId,
        sense: Sense,
        from: EntityId,
        to: EntityId,
    ) -> Result<(), KernelError> {
        let (head, tail) = match sense {
            Sense::Forward => (from, to),
            Sense::Reversed => (to, from),
        };
        let (Some(head_point), Some(tail_point)) =
            (self.sink.point_of(head), self.sink.point_of(tail))
        else {
            return Err(KernelError::Degenerate {
                what: "a trim moved an edge to a corner the body does not have",
            });
        };
        let reference = CurveRef(self.sink.curves.len());
        self.sink.curves.push(line_between(head_point, tail_point));
        let found = self
            .sink
            .edges
            .iter_mut()
            .find(|found| found.id == edge)
            .ok_or(KernelError::Degenerate {
                what: "a face names an edge the body does not have",
            })?;
        let is_straight = self
            .sink
            .curves
            .get(found.curve.0)
            .is_some_and(|curve| curve_is_straight(curve, self.sink.tolerance));
        if !is_straight {
            return Err(refuse(
                "an edge beside the blend is not a straight line, so this build cannot shorten it",
            ));
        }
        found.vertices = [head, tail];
        found.curve = reference;
        Ok(())
    }

    /// Where a face's boundary vertex moves to.
    fn endpoint(
        &mut self,
        frame: Frame,
        face: EntityId,
        edge: EntityId,
        vertex: EntityId,
    ) -> Result<EntityId, KernelError> {
        let Some(&knot) = self.model.knots.get(&vertex) else {
            return Ok(vertex);
        };
        if knot == Knot::MidFaceCap && !self.plan_of_edge.contains_key(&edge.value()) {
            return Ok(vertex);
        }
        if let Some(cap) = self.model.tangent_caps.get(&vertex)
            && !self.plan_of_edge.contains_key(&edge.value())
            && edge != cap.seam_edge
        {
            return Ok(vertex);
        }
        let point = self.endpoint_point(frame, face, edge, vertex)?;
        Ok(self.sink.vertex_at(point))
    }

    fn endpoint_point(
        &self,
        frame: Frame,
        face: EntityId,
        edge: EntityId,
        vertex: EntityId,
    ) -> Result<Point3, KernelError> {
        let carrier = if self.plan_of_edge.contains_key(&edge.value())
            || self
                .model
                .anchors
                .contains_key(&(face.value(), vertex.value()))
        {
            face
        } else {
            let faces = self.index.faces_of_edge(edge);
            let other = faces
                .iter()
                .copied()
                .find(|found| *found != face)
                .ok_or_else(|| refuse("an edge of a solid is bounded by two faces"))?;
            // The point this face's boundary moves to is the one the *other* face states: the vertex
            // walks along the edge the two share, and the trim is measured on the face beside it.
            let point = *self
                .model
                .anchors
                .get(&(other.value(), vertex.value()))
                .ok_or_else(|| {
                    refuse(
                        "a blend ends at a corner whose faces do not state where its boundary goes",
                    )
                })?;
            let Some(found) = self.body.edge(edge) else {
                return Err(KernelError::Degenerate {
                    what: "a face's loop names an edge the body does not have",
                });
            };
            let Some(curve) = self.body.curve(found.curve) else {
                return Err(KernelError::Degenerate {
                    what: "an edge states no curve",
                });
            };
            let slack = self.sink.tolerance.linear * 8.0;
            if crate::validate::distance_to_curve(curve, point) > slack
                || frame.height(point).abs() > slack
            {
                return Err(refuse(
                    "a face beside the blend is not square to the edge it ends on, so the trim \
                     would land off it",
                ));
            }
            return Ok(point);
        };
        self.model
            .anchors
            .get(&(carrier.value(), vertex.value()))
            .copied()
            .ok_or_else(|| {
                refuse("a blend ends at a corner whose faces do not state where its boundary goes")
            })
    }

    /// A piece, minted once and shared by the faces that carry it.
    fn piece(&mut self, key: Piece) -> Result<PieceUse, KernelError> {
        if let Some(found) = self.pieces.get(&key) {
            return Ok(found.clone());
        }
        let (from, to, curve) = self.piece_geometry(key)?;
        let ends = [self.sink.vertex_at(from), self.sink.vertex_at(to)];
        let edge = self.sink.push_edge(curve, ends);
        let used = PieceUse {
            edge,
            ends,
            used: None,
        };
        self.pieces.insert(key, used.clone());
        Ok(used)
    }

    /// Run `key` from `from` to `to`, recording the sense this face states.
    fn use_piece(
        &mut self,
        key: Piece,
        from: EntityId,
        to: EntityId,
    ) -> Result<(EntityId, Sense), KernelError> {
        let found = self.piece(key)?;
        let sense = if found.ends[0] == from && found.ends[1] == to {
            Sense::Forward
        } else if found.ends[0] == to && found.ends[1] == from {
            Sense::Reversed
        } else {
            return Err(refuse(
                "a blend's trim does not run between the corners its faces state",
            ));
        };
        self.record(key, sense)?;
        Ok((found.edge, sense))
    }

    fn record(&mut self, key: Piece, sense: Sense) -> Result<(), KernelError> {
        match self.pieces.get(&key).and_then(|found| found.used) {
            None => {
                if let Some(entry) = self.pieces.get_mut(&key) {
                    entry.used = Some(sense);
                }
            }
            Some(already) => {
                if already == sense {
                    // An edge of a closed solid is used once each way; the construction that put
                    // both uses on one side is a defect, not a shape.
                    return Err(KernelError::InvalidTopology { check: "edge use" });
                }
            }
        }
        Ok(())
    }

    fn piece_geometry(&self, key: Piece) -> Result<(Point3, Point3, CurveDef), KernelError> {
        match key {
            Piece::Trim { plan, side } => {
                let plan = &self.plans[plan as usize];
                let face = plan.sides[side as usize].face;
                let from = self.anchor(face, plan.ends[0])?;
                let to = self.anchor(face, plan.ends[1])?;
                Ok((from, to, line_between(from, to)))
            }
            Piece::Cross { vertex } => {
                let vertex = EntityId::new(vertex);
                let position = self.crossing(vertex)?;
                let plan = &self.plans[position];
                let from = self.anchor(plan.sides[0].face, vertex)?;
                let to = self.anchor(plan.sides[1].face, vertex)?;
                let curve = match self.shape {
                    Shape::Chamfer(_)
                    | Shape::ChamferAsymmetric { .. }
                    | Shape::ChamferDistanceAngle { .. } => line_between(from, to),
                    Shape::Fillet(radius) => {
                        let centre = plan.centre_at(self.point_of(vertex)?).ok_or(
                            KernelError::Degenerate {
                                what: "a fillet states no centre line",
                            },
                        )?;
                        let mid = from.midpoint(to);
                        let is_square = if self.model.knots.get(&vertex) == Some(&Knot::Terminal) {
                            let mut found_far: Option<bool> = None;
                            for shell in &self.body.shells {
                                for face in &shell.faces {
                                    if plan.side_of(face.id).is_some() {
                                        continue;
                                    }
                                    let touches = face.loops.iter().any(|l| {
                                        l.coedges.iter().any(|c| {
                                            self.body
                                                .edge(c.edge)
                                                .is_some_and(|e| e.vertices.contains(&vertex))
                                        })
                                    });
                                    if touches
                                        && let Some(SurfaceDef::Plane { normal, .. }) =
                                            self.body.surface(face.surface)
                                        && let Some(n) = normal.normalized()
                                    {
                                        found_far = Some(n.cross(plan.direction).length() <= 1e-6);
                                        break;
                                    }
                                }
                                if found_far.is_some() {
                                    break;
                                }
                            }
                            found_far.unwrap_or_else(|| {
                                (from - mid).dot(plan.direction).abs()
                                    <= self.sink.tolerance.linear * 16.0
                                    && (to - mid).dot(plan.direction).abs()
                                        <= self.sink.tolerance.linear * 16.0
                            })
                        } else {
                            (from - mid).dot(plan.direction).abs()
                                <= self.sink.tolerance.linear * 16.0
                                && (to - mid).dot(plan.direction).abs()
                                    <= self.sink.tolerance.linear * 16.0
                        };
                        if is_square {
                            arc_between(centre, plan.direction, radius, from, to).ok_or_else(
                                || refuse("the cross-section a fillet ends on is not an arc"),
                            )?
                        } else {
                            // Transverse non-square planar end face: exact ellipse intersection of
                            // Cylinder(centre, plan.direction, radius) with the plane through
                            // (from, to) containing the cylinder's shifted cross-section.
                            ellipse_cross_between(
                                self.body,
                                plan,
                                vertex,
                                centre,
                                radius,
                                from,
                                to,
                            )
                            .ok_or_else(|| {
                                refuse("the oblique cross-section a fillet ends on is not an ellipse")
                            })?
                        }
                    }
                };
                Ok((from, to, curve))
            }
            Piece::CapLeg { vertex, side } => {
                let vertex = EntityId::new(vertex);
                let position = self.crossing(vertex)?;
                let plan = &self.plans[position];
                let v_pt = self.point_of(vertex)?;
                let anchor = self.anchor(plan.sides[side as usize].face, vertex)?;
                Ok((v_pt, anchor, line_between(v_pt, anchor)))
            }
            Piece::CornerArc { plan, vertex } => {
                let vertex = EntityId::new(vertex);
                let plan = &self.plans[plan as usize];
                let (centre, radius, _) = self
                    .model
                    .corners
                    .get(&vertex)
                    .and_then(|corner| corner.sphere)
                    .ok_or(KernelError::Degenerate {
                        what: "a fillet corner states no sphere",
                    })?;
                let from = self.anchor(plan.sides[0].face, vertex)?;
                let to = self.anchor(plan.sides[1].face, vertex)?;
                let curve = arc_between(centre, plan.direction, radius, from, to)
                    .ok_or_else(|| refuse("the arc a corner states is not on its own sphere"))?;
                Ok((from, to, curve))
            }
            Piece::MixedCornerCurve { plan, vertex } => {
                let vertex = EntityId::new(vertex);
                let plan = &self.plans[plan as usize];
                let Shape::Fillet(radius) = self.shape else {
                    return Err(KernelError::Degenerate {
                        what: "mixed corner curve requires a fillet",
                    });
                };
                let from = self.anchor(plan.sides[0].face, vertex)?;
                let to = self.anchor(plan.sides[1].face, vertex)?;
                let v_pt = self.point_of(vertex)?;
                let centre = plan.centre_at(v_pt).ok_or(KernelError::Degenerate {
                    what: "a fillet states no centre line",
                })?;
                let curve = cylinder_curve_between(
                    centre,
                    plan.direction,
                    radius,
                    from,
                    to,
                    self.sink.tolerance,
                )?;
                Ok((from, to, curve))
            }
            Piece::MixedCornerHalf { plan, vertex, half } => {
                let vertex = EntityId::new(vertex);
                let plan = &self.plans[plan as usize];
                let Shape::Fillet(radius) = self.shape else {
                    return Err(KernelError::Degenerate {
                        what: "mixed corner curve requires a fillet",
                    });
                };
                let from = self.anchor(plan.sides[0].face, vertex)?;
                let to = self.anchor(plan.sides[1].face, vertex)?;
                let v_pt = self.point_of(vertex)?;
                let centre = plan.centre_at(v_pt).ok_or(KernelError::Degenerate {
                    what: "a fillet states no centre line",
                })?;
                let full = cylinder_curve_between(
                    centre,
                    plan.direction,
                    radius,
                    from,
                    to,
                    self.sink.tolerance,
                )?;
                let mid = full.point_at(0.5);
                let (h_from, h_to) = if half == 0 { (from, mid) } else { (mid, to) };
                let sub = cylinder_curve_between(
                    centre,
                    plan.direction,
                    radius,
                    h_from,
                    h_to,
                    self.sink.tolerance,
                )?;
                Ok((h_from, h_to, sub))
            }
            Piece::Ray { vertex, face } => {
                let vertex = EntityId::new(vertex);
                let face = EntityId::new(face);
                let from = self.anchor(face, vertex)?;
                let apex = self
                    .model
                    .corners
                    .get(&vertex)
                    .and_then(|corner| corner.apex)
                    .ok_or(KernelError::Degenerate {
                        what: "a chamfer corner states no apex",
                    })?;
                Ok((from, apex, line_between(from, apex)))
            }
        }
    }

    fn anchor(&self, face: EntityId, vertex: EntityId) -> Result<Point3, KernelError> {
        self.model
            .anchors
            .get(&(face.value(), vertex.value()))
            .copied()
            .ok_or_else(|| refuse("a blend's trim names a corner its faces do not state"))
    }

    fn point_of(&self, vertex: EntityId) -> Result<Point3, KernelError> {
        self.body
            .vertex(vertex)
            .map(|found| found.point)
            .ok_or(KernelError::Degenerate {
                what: "a blend names a corner this body does not have",
            })
    }

    /// The plan whose cross-section a chain vertex shares: the first one that ends there.
    fn crossing(&self, vertex: EntityId) -> Result<usize, KernelError> {
        let mut found: Option<usize> = None;
        for (position, plan) in self.plans.iter().enumerate() {
            if plan.ends.contains(&vertex) {
                found = Some(found.map_or(position, |current| current.min(position)));
            }
        }
        found.ok_or(KernelError::Degenerate {
            what: "a blend's cross-section names a corner no selected edge ends at",
        })
    }

    /// One blend strip: the plane or cylinder that replaces the selected edge.
    fn strip(&mut self, position: usize, plan: &Plan) -> Result<Face, KernelError> {
        let (one, two) = (
            Piece::Trim {
                plan: position as u64,
                side: 0,
            },
            Piece::Trim {
                plan: position as u64,
                side: 1,
            },
        );
        let mut loose: Vec<Loose> = Vec::with_capacity(4);
        for key in [one, two] {
            self.piece(key)?;
            loose.push(self.loose(key)?);
        }
        for end in plan.ends {
            loose.extend(self.end_pieces(position, plan, end)?);
        }
        let loop_ = self.assemble(&loose, "a blend strip does not close on itself")?;
        let has_non_circle_end = loop_.coedges.len() != 4
            || loop_.coedges.iter().any(|c| {
                let Some(e) = self.sink.edges.iter().find(|e| e.id == c.edge) else {
                    return false;
                };
                matches!(
                    self.sink.curves.get(e.curve.0),
                    Some(CurveDef::Ellipse { .. } | CurveDef::Nurbs(_))
                )
            });
        let (surface, sense, domain) = match self.shape {
            Shape::Chamfer(_)
            | Shape::ChamferAsymmetric { .. }
            | Shape::ChamferDistanceAngle { .. } => {
                let from = self.anchor(plan.sides[0].face, plan.ends[0])?;
                let to = self.anchor(plan.sides[1].face, plan.ends[0])?;
                let Some(along) = (to - from).cross(plan.direction).normalized() else {
                    return Err(refuse("a chamfer states no plane to stand on"));
                };
                let middle = plan.points[0].midpoint(plan.points[1]);
                let toward = if (middle - from).dot(along) >= 0.0 {
                    along
                } else {
                    along * -1.0
                };
                // A convex edge loses material, so the material stands away from the edge and the
                // outward normal points at it; a concave one gains material, so the normal points
                // away.
                let outward = if plan.convex { toward } else { toward * -1.0 };
                (
                    self.sink.push_surface(SurfaceDef::plane(from, outward)),
                    Sense::Forward,
                    None,
                )
            }
            Shape::Fillet(radius) if has_non_circle_end => {
                let centre = plan.centre.ok_or(KernelError::Degenerate {
                    what: "a fillet states no centre line",
                })?;
                let (nurbs, dom, surf_def) =
                    exact_cylinder_nurbs_patch(centre, plan.direction, radius, &loop_, &self.sink)?;
                let _ = nurbs;
                let patch_normal = {
                    use crate::surface_eval::SurfaceEval;
                    surf_def
                        .eval(0.5 * (dom.u0 + dom.u1), 0.5 * (dom.v0 + dom.v1))
                        .normal
                };
                let mid_pt = {
                    use crate::surface_eval::SurfaceEval;
                    surf_def
                        .eval(0.5 * (dom.u0 + dom.u1), 0.5 * (dom.v0 + dom.v1))
                        .point
                };
                let d = plan.direction;
                let radial = (mid_pt - centre) - d * (mid_pt - centre).dot(d);
                let desired = if plan.convex { radial } else { radial * -1.0 };
                let sense = if patch_normal.dot(desired) >= 0.0 {
                    Sense::Forward
                } else {
                    Sense::Reversed
                };
                (self.sink.push_surface(surf_def), sense, Some(dom))
            }
            Shape::Fillet(radius) => {
                let centre = plan.centre.ok_or(KernelError::Degenerate {
                    what: "a fillet states no centre line",
                })?;
                let sense = if plan.convex {
                    Sense::Forward
                } else {
                    Sense::Reversed
                };
                (
                    self.sink
                        .push_surface(SurfaceDef::cylinder(centre, plan.direction, radius)),
                    sense,
                    None,
                )
            }
        };
        let id = self.sink.builder.id();
        Ok(Face {
            id,
            surface,
            sense,
            loops: vec![loop_],
            domain,
            tolerance: self.sink.tolerance,
        })
    }

    /// The pieces a blend strip ends on at `end`.
    fn end_pieces(
        &mut self,
        position: usize,
        plan: &Plan,
        end: EntityId,
    ) -> Result<Vec<Loose>, KernelError> {
        let knot = *self.model.knots.get(&end).ok_or(KernelError::Degenerate {
            what: "a blend ends at a corner no selected edge ends at",
        })?;
        match knot {
            Knot::Terminal | Knot::MidFaceCap | Knot::TangentCap | Knot::Chain => {
                let key = Piece::Cross {
                    vertex: end.value(),
                };
                self.piece(key)?;
                Ok(vec![self.loose(key)?])
            }
            Knot::Corner => {
                let corner =
                    self.model
                        .corners
                        .get(&end)
                        .cloned()
                        .ok_or(KernelError::Degenerate {
                            what: "a blend ends at a corner the model does not know",
                        })?;
                if let Some((centre, radius, _)) = corner.sphere {
                    let key = Piece::CornerArc {
                        plan: position as u64,
                        vertex: end.value(),
                    };
                    // Checked before it is used: the arc's ends are the trim points the corner faces
                    // state, and its centre is the corner's own ball.
                    let (from, to, _) = self.piece_geometry(key)?;
                    let slack = self.sink.tolerance.linear * 8.0;
                    if (from.distance(centre) - radius).abs() > slack
                        || (to.distance(centre) - radius).abs() > slack
                    {
                        return Err(refuse(
                            "a corner's trims do not stand on the ball that rolls into them",
                        ));
                    }
                    self.piece(key)?;
                    Ok(vec![self.loose(key)?])
                } else if corner.mixed || corner.n_sided {
                    let split_pos = self.mixed_split_plan(end);
                    if corner.n_sided || position == split_pos {
                        let k0 = Piece::MixedCornerHalf {
                            plan: position as u64,
                            vertex: end.value(),
                            half: 0,
                        };
                        let k1 = Piece::MixedCornerHalf {
                            plan: position as u64,
                            vertex: end.value(),
                            half: 1,
                        };
                        self.piece(k0)?;
                        self.piece(k1)?;
                        Ok(vec![self.loose(k0)?, self.loose(k1)?])
                    } else {
                        let key = Piece::MixedCornerCurve {
                            plan: position as u64,
                            vertex: end.value(),
                        };
                        self.piece(key)?;
                        Ok(vec![self.loose(key)?])
                    }
                } else {
                    let mut out = Vec::with_capacity(2);
                    for side in plan.sides {
                        let key = Piece::Ray {
                            vertex: end.value(),
                            face: side.face.value(),
                        };
                        self.piece(key)?;
                        out.push(self.loose(key)?);
                    }
                    Ok(out)
                }
            }
        }
    }

    /// A piece as a free segment: how it runs when no face has fixed its sense yet.
    fn loose(&self, key: Piece) -> Result<Loose, KernelError> {
        let found = self.pieces.get(&key).ok_or(KernelError::Degenerate {
            what: "a blend names a piece it has not minted",
        })?;
        let forced = found.used.map(|sense| match sense {
            // The faces that already carry this piece run it one way, so the next runs it the other:
            // an edge of a closed solid is used once each way.
            Sense::Forward => [found.ends[1], found.ends[0]],
            Sense::Reversed => [found.ends[0], found.ends[1]],
        });
        Ok(Loose {
            key,
            edge: found.edge,
            ends: found.ends,
            forced,
        })
    }

    /// The cyclic run of pieces that closes `loose`, honouring the senses already fixed.
    fn assemble(&mut self, loose: &[Loose], why: &'static str) -> Result<Loop, KernelError> {
        let Some(coedges) = cyclic(loose) else {
            return Err(refuse(why));
        };
        for (key, _, sense) in &coedges {
            self.record(*key, *sense)?;
        }
        Ok(Loop {
            coedges: coedges
                .into_iter()
                .map(|(_, edge, sense)| Coedge {
                    edge,
                    sense,
                    pcurve: None,
                })
                .collect(),
            split: None,
            internal: false,
        })
    }

    fn mixed_split_plan(&self, vertex: EntityId) -> usize {
        let mut candidates: Vec<usize> = self
            .plans
            .iter()
            .enumerate()
            .filter(|(_, p)| p.ends.contains(&vertex))
            .map(|(i, _)| i)
            .collect();
        let convex_n = candidates.iter().filter(|&&i| self.plans[i].convex).count();
        let want_convex = convex_n == 1;
        candidates
            .iter()
            .copied()
            .find(|&i| self.plans[i].convex == want_convex)
            .unwrap_or_else(|| candidates.pop().unwrap_or(0))
    }

    /// One three-edge fillet corner: the octant of the ball or a mixed Coons NURBS setback patch.
    fn patches(&mut self, vertex: EntityId, corner: &Corner) -> Result<Vec<Face>, KernelError> {
        if corner.n_sided {
            return self.n_sided_g1_patches(vertex);
        }
        Ok(self.patch(vertex, corner)?.into_iter().collect())
    }

    /// Construct a self-contained `G^1`-continuous `N >= 4`-sided NURBS corner fill at `vertex`
    /// by splitting each of the `N` ribbon end-curves at `0.5` and subdividing into `N` quad
    /// Hermite Coons patches meeting at a central point `P_c` with common normal `N_c`.
    fn n_sided_g1_patches(&mut self, vertex: EntityId) -> Result<Vec<Face>, KernelError> {
        let mut loose: Vec<Loose> = Vec::new();
        let mut plan_positions: Vec<usize> = Vec::new();
        for (position, plan) in self.plans.iter().enumerate() {
            if !plan.ends.contains(&vertex) {
                continue;
            }
            plan_positions.push(position);
            for half in [0u8, 1u8] {
                let key = Piece::MixedCornerHalf {
                    plan: position as u64,
                    vertex: vertex.value(),
                    half,
                };
                self.piece(key)?;
                loose.push(self.loose(key)?);
            }
        }
        let n_sides = plan_positions.len();
        if n_sides < 4 || loose.len() != 2 * n_sides {
            return Err(refuse(
                "an N-sided corner patch needs at least four ribbon end-curves",
            ));
        }
        let mut loop_ =
            self.assemble(&loose, "an N-sided corner patch does not close on itself")?;

        // Identify the midpoint vertex `M_p` for each incident plan (shared between half 0 and half 1)
        // and the inward cross-boundary tangent `T_p` pointing from the ribbon into the corner.
        let v_pt = self.point_of(vertex)?;
        let mut mid_vertex_to_plan: BTreeMap<u64, usize> = BTreeMap::new();
        let mut plan_tangent: BTreeMap<usize, Vector3> = BTreeMap::new();
        let mut plan_outward: BTreeMap<usize, Vector3> = BTreeMap::new();
        for &pos in &plan_positions {
            let k0 = Piece::MixedCornerHalf {
                plan: pos as u64,
                vertex: vertex.value(),
                half: 0,
            };
            let (_, mid_pt, _) = self.piece_geometry(k0)?;
            let l0 = self.loose(k0)?;
            let mid_vid = l0.ends[1];
            mid_vertex_to_plan.insert(mid_vid.value(), pos);
            let plan = &self.plans[pos];
            // Tangent pointing from the ribbon into the corner patch
            let t_in = if plan.ends[1] == vertex {
                plan.direction
            } else {
                plan.direction * -1.0
            };
            plan_tangent.insert(pos, t_in);
            let n_out = if let Some(c) = plan.centre_at(v_pt) {
                let r = (mid_pt - c) - plan.direction * (mid_pt - c).dot(plan.direction);
                let unit = r
                    .normalized()
                    .unwrap_or_else(|| plan.sides[0].outward + plan.sides[1].outward);
                if plan.convex { unit } else { unit * -1.0 }
            } else {
                (plan.sides[0].outward + plan.sides[1].outward)
                    .normalized()
                    .unwrap_or(Vector3::new(0.0, 0.0, 1.0))
            };
            plan_outward.insert(pos, n_out);
        }

        // Rotate `loop_.coedges` so index 0 starts at a midpoint vertex `M_0`.
        let start_idx = loop_
            .coedges
            .iter()
            .position(|c| {
                let Some(e) = self.sink.edges.iter().find(|e| e.id == c.edge) else {
                    return false;
                };
                let start_v = match c.sense {
                    Sense::Forward => e.vertices[0],
                    Sense::Reversed => e.vertices[1],
                };
                mid_vertex_to_plan.contains_key(&start_v.value())
            })
            .ok_or_else(|| refuse("N-sided corner loop has no midpoint vertex"))?;
        loop_.coedges.rotate_left(start_idx);

        // Extract the `N` midpoint vertices `M_i`, tangents `T_i`, and average normal `N_c`.
        let mut mid_vids: Vec<EntityId> = Vec::with_capacity(n_sides);
        let mut mid_pts: Vec<Point3> = Vec::with_capacity(n_sides);
        let mut tangents_in: Vec<Vector3> = Vec::with_capacity(n_sides);
        let mut n_sum = Vector3::new(0.0, 0.0, 0.0);
        for i in 0..n_sides {
            let c = &loop_.coedges[2 * i];
            let edge =
                self.sink
                    .edges
                    .iter()
                    .find(|e| e.id == c.edge)
                    .ok_or(KernelError::Degenerate {
                        what: "missing half-edge in N-sided corner",
                    })?;
            let m_vid = match c.sense {
                Sense::Forward => edge.vertices[0],
                Sense::Reversed => edge.vertices[1],
            };
            let m_pt = self.sink.point_of(m_vid).ok_or(KernelError::Degenerate {
                what: "missing midpoint vertex in N-sided corner",
            })?;
            let pos = *mid_vertex_to_plan.get(&m_vid.value()).ok_or_else(|| {
                refuse("N-sided corner half-edge does not start at a ribbon midpoint")
            })?;
            mid_vids.push(m_vid);
            mid_pts.push(m_pt);
            tangents_in.push(plan_tangent[&pos]);
            n_sum = n_sum + plan_outward[&pos];
        }
        let n_c = n_sum
            .normalized()
            .unwrap_or_else(|| Vector3::new(0.0, 0.0, 1.0));
        let mut p_avg = Vector3::new(0.0, 0.0, 0.0);
        for &m in &mid_pts {
            p_avg = p_avg + Vector3::from(m);
        }
        p_avg = p_avg * (1.0 / n_sides as f64);
        let p_avg_pt = Point3::new(p_avg.x, p_avg.y, p_avg.z);
        let mut height_sum = 0.0;
        for (i, &m) in mid_pts.iter().enumerate() {
            let chord = m.distance(p_avg_pt);
            height_sum += tangents_in[i].dot(n_c) * chord * 0.25;
        }
        let p_c = p_avg_pt + n_c * (height_sum / n_sides as f64);
        let pc_vid = self.sink.builder.id();
        self.sink.vertices.push(Vertex {
            id: pc_vid,
            point: p_c,
            tolerance: self.sink.tolerance,
        });

        // Build `N` G^1 radial spoke curves `S_i: M_i -> P_c` with start tangent along `T_i`
        // and end tangent in the tangent plane `⊥ N_c` at `P_c`.
        let mut spoke_edges: Vec<EntityId> = Vec::with_capacity(n_sides);
        let mut spoke_curves: Vec<CurveDef> = Vec::with_capacity(n_sides);
        for i in 0..n_sides {
            let m = mid_pts[i];
            let l_i = m.distance(p_c).max(self.sink.tolerance.linear * 16.0);
            let t_start = tangents_in[i];
            let raw_end = Vector3::from(p_c) - Vector3::from(m);
            let proj_end = raw_end - n_c * raw_end.dot(n_c);
            let t_end = proj_end.normalized().unwrap_or(t_start);
            let c0 = m;
            let c1 = m + t_start * (l_i / 3.0);
            let c2 = p_c + t_end * (-l_i / 3.0);
            let c3 = p_c;
            let nc = cadio_model::NurbsCurve::new(
                3,
                vec![c0, c1, c2, c3],
                vec![1.0; 4],
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .map_err(|_| KernelError::Degenerate {
                what: "N-sided corner spoke curve construction failed",
            })?;
            let curve = CurveDef::Nurbs(nc);
            let eid = self.sink.push_edge(curve.clone(), [mid_vids[i], pc_vid]);
            spoke_edges.push(eid);
            spoke_curves.push(curve);
        }

        // Build `N` G^1-continuous bicubic NURBS quad patches around `P_c`.
        let mut faces_out = Vec::with_capacity(n_sides);
        for i in 0..n_sides {
            let next = (i + 1) % n_sides;
            let c_u0 = &loop_.coedges[2 * i];
            let c_v1 = &loop_.coedges[2 * i + 1];
            let e_u0 = self
                .sink
                .edges
                .iter()
                .find(|e| e.id == c_u0.edge)
                .expect("edge u0");
            let e_v1 = self
                .sink
                .edges
                .iter()
                .find(|e| e.id == c_v1.edge)
                .expect("edge v1");
            let curve_u0 = self.sink.curves[e_u0.curve.0].clone();
            let curve_v1 = self.sink.curves[e_v1.curve.0].clone();
            let quad_curves = [
                (curve_u0, c_u0.sense),
                (curve_v1, c_v1.sense),
                (spoke_curves[next].clone(), Sense::Reversed),
                (spoke_curves[i].clone(), Sense::Reversed),
            ];
            let mut nurbs = g1_hermite_coons_patch(
                &quad_curves,
                tangents_in[i],
                tangents_in[next],
                n_c,
                self.sink.tolerance,
            )?;
            for side in [
                crate::nurbs_ops::SurfaceSide::LowU,
                crate::nurbs_ops::SurfaceSide::HighU,
                crate::nurbs_ops::SurfaceSide::LowV,
                crate::nurbs_ops::SurfaceSide::HighV,
            ] {
                if let Ok(ext) = crate::nurbs_ops::extrapolate_surface(&nurbs, side, 0.05) {
                    nurbs = ext;
                }
            }
            use crate::surface_eval::SurfaceEval;
            let (du, dv) = nurbs.domain();
            let surf_dom = Domain::new(du[0], du[1], dv[0], dv[1]);
            let surf_def = SurfaceDef::Nurbs(Box::new(nurbs));
            let patch_normal = surf_def
                .eval(0.5 * (du[0] + du[1]), 0.5 * (dv[0] + dv[1]))
                .normal;
            let sense = if patch_normal.dot(n_c) >= 0.0 {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            let corners_uv = [
                Point2::new(0.0, 0.0),
                Point2::new(1.0, 0.0),
                Point2::new(1.0, 1.0),
                Point2::new(0.0, 1.0),
            ];
            let mut quad_loop = Loop {
                coedges: vec![
                    Coedge {
                        edge: c_u0.edge,
                        sense: c_u0.sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: c_v1.edge,
                        sense: c_v1.sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: spoke_edges[next],
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: spoke_edges[i],
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ],
                split: None,
                internal: false,
            };
            let pcurves = [
                (corners_uv[0], corners_uv[1]),
                (corners_uv[1], corners_uv[2]),
                (corners_uv[2], corners_uv[3]),
                (corners_uv[3], corners_uv[0]),
            ];
            for (coedge, (a, b)) in quad_loop.coedges.iter_mut().zip(pcurves) {
                let (p0, p1) = match coedge.sense {
                    Sense::Forward => (a, b),
                    Sense::Reversed => (b, a),
                };
                coedge.pcurve = Some(cadio_model::PCurve::Line2 { from: p0, to: p1 });
            }
            let surface = self.sink.push_surface(surf_def);
            let id = self.sink.builder.id();
            faces_out.push(Face {
                id,
                surface,
                sense,
                loops: vec![quad_loop],
                domain: Some(surf_dom),
                tolerance: self.sink.tolerance,
            });
        }
        Ok(faces_out)
    }

    fn patch(&mut self, vertex: EntityId, corner: &Corner) -> Result<Option<Face>, KernelError> {
        if corner.mixed {
            let split_pos = self.mixed_split_plan(vertex);
            let mut loose: Vec<Loose> = Vec::with_capacity(4);
            for (position, plan) in self.plans.iter().enumerate() {
                if !plan.ends.contains(&vertex) {
                    continue;
                }
                if position == split_pos {
                    for half in [0u8, 1u8] {
                        let key = Piece::MixedCornerHalf {
                            plan: position as u64,
                            vertex: vertex.value(),
                            half,
                        };
                        self.piece(key)?;
                        loose.push(self.loose(key)?);
                    }
                } else {
                    let key = Piece::MixedCornerCurve {
                        plan: position as u64,
                        vertex: vertex.value(),
                    };
                    self.piece(key)?;
                    loose.push(self.loose(key)?);
                }
            }
            if loose.len() != 4 {
                return Err(refuse(
                    "a mixed corner patch needs four boundary segments from the three strips",
                ));
            }
            let mut loop_ =
                self.assemble(&loose, "a mixed corner patch does not close on itself")?;
            let curves: Vec<(CurveDef, Sense)> = loop_
                .coedges
                .iter()
                .map(|c| {
                    let edge = self
                        .sink
                        .edges
                        .iter()
                        .find(|e| e.id == c.edge)
                        .expect("minted edge");
                    (self.sink.curves[edge.curve.0].clone(), c.sense)
                })
                .collect();
            let mut nurbs = coons_patch_surface_4(&curves, self.sink.tolerance)?;
            for side in [
                crate::nurbs_ops::SurfaceSide::LowU,
                crate::nurbs_ops::SurfaceSide::HighU,
                crate::nurbs_ops::SurfaceSide::LowV,
                crate::nurbs_ops::SurfaceSide::HighV,
            ] {
                if let Ok(ext) = crate::nurbs_ops::extrapolate_surface(&nurbs, side, 0.05) {
                    nurbs = ext;
                }
            }
            use crate::surface_eval::SurfaceEval;
            let (du, dv) = nurbs.domain();
            let surf_dom = Domain::new(du[0], du[1], dv[0], dv[1]);
            let surf_def = SurfaceDef::Nurbs(Box::new(nurbs));
            let u_mid = 0.5 * (du[0] + du[1]);
            let v_mid = 0.5 * (dv[0] + dv[1]);
            let patch_normal = surf_def.eval(u_mid, v_mid).normal;
            let split_plan = &self.plans[split_pos];
            let v_pt = self.point_of(vertex)?;
            let a0 = self.anchor(split_plan.sides[0].face, vertex)?;
            let a1 = self.anchor(split_plan.sides[1].face, vertex)?;
            let mid_pt = Point3::new(
                0.5 * (a0.x + a1.x),
                0.5 * (a0.y + a1.y),
                0.5 * (a0.z + a1.z),
            );
            let strip_outward = if let Some(c) = split_plan.centre_at(v_pt) {
                let d = split_plan.direction;
                let radial = (mid_pt - c) - d * (mid_pt - c).dot(d);
                let unit = radial.normalized().unwrap_or(patch_normal);
                if split_plan.convex { unit } else { unit * -1.0 }
            } else {
                patch_normal
            };
            let sense = if patch_normal.dot(strip_outward) >= 0.0 {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            let corners_3d = [
                eval_oriented_curve(&curves[0].0, curves[0].1, 0.0),
                eval_oriented_curve(&curves[0].0, curves[0].1, 1.0),
                eval_oriented_curve(&curves[1].0, curves[1].1, 1.0),
                eval_oriented_curve(&curves[3].0, curves[3].1, 0.0),
            ];
            let corners_uv: Vec<Point2> = corners_3d
                .iter()
                .map(|&p| {
                    surf_def
                        .closest_point(p, Some(surf_dom), self.sink.tolerance.linear)
                        .map_or(Point2::new(0.0, 0.0), |pr| Point2::new(pr.u, pr.v))
                })
                .collect();
            let pcurves = [
                (corners_uv[0], corners_uv[1]),
                (corners_uv[1], corners_uv[2]),
                (corners_uv[2], corners_uv[3]),
                (corners_uv[3], corners_uv[0]),
            ];
            for (coedge, (a, b)) in loop_.coedges.iter_mut().zip(pcurves) {
                let (p0, p1) = match coedge.sense {
                    Sense::Forward => (a, b),
                    Sense::Reversed => (b, a),
                };
                coedge.pcurve = Some(cadio_model::PCurve::Line2 { from: p0, to: p1 });
            }
            let surface = self.sink.push_surface(surf_def);
            let id = self.sink.builder.id();
            return Ok(Some(Face {
                id,
                surface,
                sense,
                loops: vec![loop_],
                domain: Some(surf_dom),
                tolerance: self.sink.tolerance,
            }));
        }
        let Some((centre, radius, sense)) = corner.sphere else {
            // A chamfer corner is closed by the rays its strips already carry: nothing to add.
            return Ok(None);
        };
        let mut loose: Vec<Loose> = Vec::with_capacity(3);
        for (position, plan) in self.plans.iter().enumerate() {
            if !plan.ends.contains(&vertex) {
                continue;
            }
            let key = Piece::CornerArc {
                plan: position as u64,
                vertex: vertex.value(),
            };
            self.piece(key)?;
            loose.push(self.loose(key)?);
        }
        if loose.len() != 3 {
            return Err(refuse(
                "a corner patch needs the three arcs of the three edges that meet there",
            ));
        }
        let loop_ = self.assemble(&loose, "a corner patch does not close on itself")?;
        let surface = self.sink.push_surface(SurfaceDef::sphere(centre, radius));
        let id = self.sink.builder.id();
        Ok(Some(Face {
            id,
            surface,
            // The ball's own interior is the material a convex corner keeps (`Sense::Forward`),
            // and for an all-concave notch corner the material stands outside the ball
            // (`Sense::Reversed`).
            sense,
            loops: vec![loop_],
            domain: None,
            tolerance: self.sink.tolerance,
        }))
    }

    /// Planar setback end-cap closing an open fillet/chamfer at a mid-face termination vertex.
    fn mid_face_cap(&mut self, vertex: EntityId) -> Result<Face, KernelError> {
        let position = self.crossing(vertex)?;
        let plan = &self.plans[position];
        let v_pt = self.point_of(vertex)?;
        let leg0 = Piece::CapLeg {
            vertex: vertex.value(),
            side: 0,
        };
        let leg1 = Piece::CapLeg {
            vertex: vertex.value(),
            side: 1,
        };
        let cross = Piece::Cross {
            vertex: vertex.value(),
        };
        self.piece(leg0)?;
        self.piece(leg1)?;
        self.piece(cross)?;
        let loose = [self.loose(leg0)?, self.loose(cross)?, self.loose(leg1)?];
        let loop_ = self.assemble(&loose, "a mid-face setback cap does not close on itself")?;
        // Outward normal along `plan.direction` pointing away from the solid into the notch:
        // if `vertex == plan.ends[0]`, the solid is on `+plan.direction` so outward is `+plan.direction`
        // for a convex fillet (or `-plan.direction` for concave).
        let away = if vertex == plan.ends[0] {
            plan.direction
        } else {
            plan.direction * -1.0
        };
        let normal = if plan.convex { away } else { away * -1.0 };
        let frame = Frame::of(v_pt, normal).ok_or(KernelError::Degenerate {
            what: "mid-face cap has degenerate frame",
        })?;
        let domain = loop_domain(frame, std::slice::from_ref(&loop_), &self.sink);
        let surface = self.sink.push_surface(SurfaceDef::plane(v_pt, normal));
        let id = self.sink.builder.id();
        Ok(Face {
            id,
            surface,
            sense: Sense::Forward,
            loops: vec![loop_],
            domain,
            tolerance: self.sink.tolerance,
        })
    }
}

#[derive(Clone, Copy)]
struct Loose {
    key: Piece,
    edge: EntityId,
    ends: [EntityId; 2],
    /// The direction a face that already carries this piece leaves for the next one.
    forced: Option<[EntityId; 2]>,
}

/// The pieces as one closed run, each with the sense that runs it.
fn cyclic(loose: &[Loose]) -> Option<Vec<(Piece, EntityId, Sense)>> {
    if loose.is_empty() {
        return None;
    }
    let attempt = |start: usize, flipped: bool| -> Option<Vec<(Piece, EntityId, Sense)>> {
        let mut used = vec![false; loose.len()];
        let origin = if flipped {
            loose[start].ends[1]
        } else {
            loose[start].ends[0]
        };
        if let Some([from, _]) = loose[start].forced
            && from != origin
        {
            return None;
        }
        used[start] = true;
        let mut at = if flipped {
            loose[start].ends[0]
        } else {
            loose[start].ends[1]
        };
        let mut out = vec![(
            loose[start].key,
            loose[start].edge,
            if flipped {
                Sense::Reversed
            } else {
                Sense::Forward
            },
        )];
        while out.len() < loose.len() {
            let mut step: Option<(usize, Sense, EntityId)> = None;
            for (index, piece) in loose.iter().enumerate() {
                if used[index] {
                    continue;
                }
                let (sense, next) = if piece.ends[0] == at {
                    (Sense::Forward, piece.ends[1])
                } else if piece.ends[1] == at {
                    (Sense::Reversed, piece.ends[0])
                } else {
                    continue;
                };
                if let Some([from, _]) = piece.forced
                    && from != at
                {
                    continue;
                }
                step = Some((index, sense, next));
                break;
            }
            let (index, sense, next) = step?;
            used[index] = true;
            out.push((loose[index].key, loose[index].edge, sense));
            at = next;
        }
        (at == origin).then_some(out)
    };
    for start in 0..loose.len() {
        for flipped in [false, true] {
            if let Some(found) = attempt(start, flipped) {
                return Some(found);
            }
        }
    }
    None
}

fn line_between(from: Point3, to: Point3) -> CurveDef {
    CurveDef::line(from, to)
}

/// The short arc from `from` to `to` about `centre`, in the plane square to `normal`.
fn arc_between(
    centre: Point3,
    normal: Vector3,
    radius: f64,
    from: Point3,
    to: Point3,
) -> Option<CurveDef> {
    let normal = normal.normalized()?;
    let (right, up) = CurveDef::basis(normal);
    let angle = |point: Point3| {
        let offset = point - centre;
        offset.dot(up).atan2(offset.dot(right))
    };
    let start = angle(from);
    let mut span = angle(to) - start;
    while span > std::f64::consts::PI {
        span -= TAU;
    }
    while span < -std::f64::consts::PI {
        span += TAU;
    }
    if span.abs() <= 1e-9 {
        return None;
    }
    Some(CurveDef::Circle {
        centre,
        normal,
        radius,
        start,
        span,
    })
}

/// Exact ellipse intersection arc of `Cylinder(centre, plan.direction, radius)` with the
/// transverse end plane `far` at `vertex`, running from `from` to `to`.
fn ellipse_cross_between(
    body: &Body,
    plan: &Plan,
    vertex: EntityId,
    centre: Point3,
    radius: f64,
    from: Point3,
    to: Point3,
) -> Option<CurveDef> {
    let mut far_plane: Option<(Point3, Vector3)> = None;
    for shell in &body.shells {
        for face in &shell.faces {
            if plan.side_of(face.id).is_some() {
                continue;
            }
            let touches = face.loops.iter().any(|l| {
                l.coedges.iter().any(|c| {
                    body.edge(c.edge)
                        .is_some_and(|e| e.vertices.contains(&vertex))
                })
            });
            if touches
                && let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface)
                && let Some(n) = normal.normalized()
            {
                far_plane = Some((*origin, n));
                break;
            }
        }
    }
    let (origin, far_n) = far_plane?;
    let d = plan.direction.normalized()?;
    let denom = d.dot(far_n);
    if denom.abs() <= 1e-9 {
        return None;
    }
    let c_e = centre + d * ((origin - centre).dot(far_n) / denom);
    let minor_dir = d.cross(far_n).normalized()?;
    let v_perp = d.cross(minor_dir).normalized()?;
    let major_vec = v_perp - d * (v_perp.dot(far_n) / denom);
    let major = radius * major_vec.length();
    let x_axis = major_vec.normalized()?;
    let ell_normal = x_axis.cross(minor_dir).normalized()?;
    let angle = |p: Point3| {
        let off = p - c_e;
        (off.dot(minor_dir) / radius).atan2(off.dot(x_axis) / major)
    };
    let start = angle(from);
    let mut span = angle(to) - start;
    while span > std::f64::consts::PI {
        span -= TAU;
    }
    while span < -std::f64::consts::PI {
        span += TAU;
    }
    if span.abs() <= 1e-9 {
        return None;
    }
    Some(CurveDef::Ellipse {
        centre: c_e,
        normal: ell_normal,
        x_axis,
        major,
        minor: radius,
        start,
        span,
    })
}

/// Geodesic curve on a cylinder `(centre, direction, radius)` from `from` to `to`.
/// Returns an exact `Circle` arc when `from` and `to` lie in a common cross-section plane,
/// or a cubic `NurbsCurve` along the cylinder's `(u, theta)` geodesic otherwise.
fn cylinder_curve_between(
    centre: Point3,
    direction: Vector3,
    radius: f64,
    from: Point3,
    to: Point3,
    tolerance: Tolerance,
) -> Result<CurveDef, KernelError> {
    let axis = direction.normalized().ok_or(KernelError::Degenerate {
        what: "cylinder direction is zero",
    })?;
    let u0 = (from - centre).dot(axis);
    let u1 = (to - centre).dot(axis);
    if (u1 - u0).abs() <= tolerance.linear * 16.0 {
        let mid_centre = centre + axis * (0.5 * (u0 + u1));
        if let Some(arc) = arc_between(mid_centre, axis, radius, from, to) {
            return Ok(arc);
        }
    }
    let (right, up) = CurveDef::basis(axis);
    let angle_of = |p: Point3| {
        let d = p - centre;
        d.dot(up).atan2(d.dot(right))
    };
    let th0 = angle_of(from);
    let mut dth = angle_of(to) - th0;
    while dth > std::f64::consts::PI {
        dth -= TAU;
    }
    while dth < -std::f64::consts::PI {
        dth += TAU;
    }
    let eval = |t: f64| {
        let u = u0 + (u1 - u0) * t;
        let th = th0 + dth * t;
        let (s, c) = th.sin_cos();
        centre + axis * u + (right * c + up * s) * radius
    };
    let fit_tol = (tolerance.linear * 0.01).clamp(1e-11, 1e-8);
    let nurbs = crate::nurbs_ops::fit_cubic_curve(eval, fit_tol, 128)?;
    Ok(CurveDef::Nurbs(nurbs))
}

/// Evaluate an oriented curve at `t in [0, 1]`.
fn eval_oriented_curve(curve: &CurveDef, sense: Sense, t: f64) -> Point3 {
    let u = match sense {
        Sense::Forward => t,
        Sense::Reversed => 1.0 - t,
    };
    curve.point_at(u)
}

/// Cubic B-spline basis values `N_{i,3}(t)` on a clamped knot vector.
fn cubic_bspline_basis(knots: &[f64], n_ctrl: usize, t: f64) -> Vec<f64> {
    let mut basis = vec![0.0; n_ctrl];
    let t = t.clamp(knots[0], knots[knots.len() - 1]);
    // Degree 0
    for i in 0..n_ctrl {
        let in_span = if t >= knots[knots.len() - 1] {
            i == n_ctrl - 1
        } else {
            t >= knots[i] && t < knots[i + 1]
        };
        if in_span {
            basis[i] = 1.0;
        }
    }
    // Elevate to degree 3
    for deg in 1..=3 {
        let mut next = vec![0.0; n_ctrl];
        for i in 0..n_ctrl {
            let d1 = knots[i + deg] - knots[i];
            let d2 = knots[i + deg + 1] - knots[i + 1];
            let a = if d1.abs() > 1e-15 {
                (t - knots[i]) / d1 * basis[i]
            } else {
                0.0
            };
            let b = if d2.abs() > 1e-15 && i + 1 < n_ctrl {
                (knots[i + deg + 1] - t) / d2 * basis[i + 1]
            } else {
                0.0
            };
            next[i] = a + b;
        }
        basis = next;
    }
    basis
}

/// Choose an adaptive spine sample count bounded by chordal sagitta and `RadiusLaw` variation.
fn adaptive_spine_samples(
    eval: impl Fn(f64) -> Point3,
    law: Option<&RadiusLaw>,
    closed: bool,
    tolerance: Tolerance,
) -> usize {
    const PROBE_SEGMENTS: usize = 16;
    let mut total_len = 0.0;
    let mut max_sagitta = 0.0_f64;
    let mut prev = eval(0.0);
    for i in 0..PROBE_SEGMENTS {
        let t0 = i as f64 / PROBE_SEGMENTS as f64;
        let t1 = (i + 1) as f64 / PROBE_SEGMENTS as f64;
        let tm = 0.5 * (t0 + t1);
        let next = eval(t1);
        let mid = eval(tm);
        total_len += prev.distance(next);
        let chord_mid = Point3::new(
            0.5 * (prev.x + next.x),
            0.5 * (prev.y + next.y),
            0.5 * (prev.z + next.z),
        );
        max_sagitta = max_sagitta.max(mid.distance(chord_mid));
        prev = next;
    }

    let chord_tol = (tolerance.linear * 1.0e4)
        .max(total_len * 1.0e-3)
        .max(1.0e-3);
    let n_geom = if max_sagitta <= 1.0e-9 {
        0usize
    } else {
        (PROBE_SEGMENTS as f64 * (max_sagitta / chord_tol).sqrt()).ceil() as usize
    };

    let law_tol = (tolerance.linear * 1.0e3).max(1.0e-3);
    let n_law = match law {
        None | Some(RadiusLaw::Constant(_)) | Some(RadiusLaw::Linear { .. }) => 0usize,
        Some(RadiusLaw::Smooth { start, end }) => {
            let dr = (end - start).abs();
            if dr <= law_tol {
                0usize
            } else {
                (0.75 * dr / law_tol).sqrt().ceil() as usize
            }
        }
        Some(RadiusLaw::Table(pts)) => pts.len().saturating_mul(16).max(48),
    };

    let raw = n_geom.max(n_law);
    if closed {
        raw.clamp(24, 64)
    } else {
        raw.clamp(12, 48)
    }
}

/// Extrapolate `surface` along `side` only when that parameter direction is polynomial or low-span
/// (at most 2 spans), avoiding knot/control-point explosion on multi-span fitted surfaces.
fn extrapolate_surface_if_low_span(
    surface: &mut NurbsSurface,
    side: crate::nurbs_ops::SurfaceSide,
    distance: f64,
) {
    let (knots, degree) = match side {
        crate::nurbs_ops::SurfaceSide::LowU | crate::nurbs_ops::SurfaceSide::HighU => {
            (&surface.knots_u, surface.degree_u)
        }
        crate::nurbs_ops::SurfaceSide::LowV | crate::nurbs_ops::SurfaceSide::HighV => {
            (&surface.knots_v, surface.degree_v)
        }
    };
    let clamped_pad = degree + 1;
    let interior_len = knots.len().saturating_sub(2 * clamped_pad);
    if interior_len > degree {
        return;
    }
    if let Ok(ext) = crate::nurbs_ops::extrapolate_surface(surface, side, distance) {
        *surface = ext;
    }
}

/// Build a uniform clamped cubic B-spline knot vector with `spans` spans.
fn uniform_cubic_knots(spans: usize) -> Vec<f64> {
    let n = spans + 3;
    let mut knots = Vec::with_capacity(n + 4);
    knots.extend(std::iter::repeat_n(0.0, 4));
    for i in 1..spans {
        knots.push(i as f64 / spans as f64);
    }
    knots.extend(std::iter::repeat_n(1.0, 4));
    knots
}

/// Interpolate `eval(t)` at Greville abscissae on a uniform clamped cubic B-spline with `spans` spans.
fn fit_uniform_cubic(
    eval: impl Fn(f64) -> Point3,
    spans: usize,
) -> Result<Vec<Point3>, KernelError> {
    let n = spans + 3;
    let knots = uniform_cubic_knots(spans);
    let greville: Vec<f64> = (0..n)
        .map(|i| (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0)
        .collect();
    let mut mat = vec![vec![0.0; n + 3]; n];
    for (row, &g) in greville.iter().enumerate() {
        let b = cubic_bspline_basis(&knots, n, g);
        mat[row][..n].copy_from_slice(&b[..n]);
        let pt = eval(g);
        mat[row][n] = pt.x;
        mat[row][n + 1] = pt.y;
        mat[row][n + 2] = pt.z;
    }
    // Gaussian elimination with partial pivoting
    for col in 0..n {
        let pivot = (col..n)
            .max_by(|a, b| mat[*a][col].abs().total_cmp(&mat[*b][col].abs()))
            .ok_or(KernelError::Degenerate {
                what: "singular cubic spline interpolation matrix",
            })?;
        if mat[pivot][col].abs() <= 1e-14 {
            return Err(KernelError::Degenerate {
                what: "singular cubic spline interpolation matrix",
            });
        }
        mat.swap(col, pivot);
        let diag = mat[col][col];
        for val in &mut mat[col][col..(n + 3)] {
            *val /= diag;
        }
        for r in 0..n {
            if r == col {
                continue;
            }
            let factor = mat[r][col];
            let (row_r, row_col) = if r < col {
                let (lo, hi) = mat.split_at_mut(col);
                (&mut lo[r], &hi[0])
            } else {
                let (lo, hi) = mat.split_at_mut(r);
                (&mut hi[0], &lo[col])
            };
            for (dst, &src) in row_r[col..(n + 3)].iter_mut().zip(&row_col[col..(n + 3)]) {
                *dst -= factor * src;
            }
        }
    }
    Ok((0..n)
        .map(|i| Point3::new(mat[i][n], mat[i][n + 1], mat[i][n + 2]))
        .collect())
}

/// Build a bicubic `NurbsSurface` bilinear Coons patch from 4 oriented boundary curves
/// `(c0: P0->P1, c1: P1->P2, c2: P2->P3, c3: P3->P0)`.
fn coons_patch_surface_4(
    curves: &[(CurveDef, Sense)],
    _tolerance: Tolerance,
) -> Result<NurbsSurface, KernelError> {
    if curves.len() != 4 {
        return Err(KernelError::Degenerate {
            what: "Coons patch requires four boundary curves",
        });
    }
    let spans = 4usize;
    let n = spans + 3;
    let knots = uniform_cubic_knots(spans);
    let greville: Vec<f64> = (0..n)
        .map(|i| (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0)
        .collect();

    let c_u0 = fit_uniform_cubic(|u| eval_oriented_curve(&curves[0].0, curves[0].1, u), spans)?;
    let c_v1 = fit_uniform_cubic(|v| eval_oriented_curve(&curves[1].0, curves[1].1, v), spans)?;
    let c_u1 = fit_uniform_cubic(
        |u| eval_oriented_curve(&curves[2].0, curves[2].1, 1.0 - u),
        spans,
    )?;
    let c_v0 = fit_uniform_cubic(
        |v| eval_oriented_curve(&curves[3].0, curves[3].1, 1.0 - v),
        spans,
    )?;

    let p0 = eval_oriented_curve(&curves[0].0, curves[0].1, 0.0);
    let p1 = eval_oriented_curve(&curves[0].0, curves[0].1, 1.0);
    let p2 = eval_oriented_curve(&curves[1].0, curves[1].1, 1.0);
    let p3 = eval_oriented_curve(&curves[3].0, curves[3].1, 0.0);

    let mut control = Vec::with_capacity(n);
    for i in 0..n {
        let gu = greville[i];
        let mut row = Vec::with_capacity(n);
        for j in 0..n {
            let gv = greville[j];
            let bilinear = Vector3::from(p0) * ((1.0 - gu) * (1.0 - gv))
                + Vector3::from(p1) * (gu * (1.0 - gv))
                + Vector3::from(p3) * ((1.0 - gu) * gv)
                + Vector3::from(p2) * (gu * gv);
            let pt = Vector3::from(c_u0[i]) * (1.0 - gv)
                + Vector3::from(c_u1[i]) * gv
                + Vector3::from(c_v0[j]) * (1.0 - gu)
                + Vector3::from(c_v1[j]) * gu
                - bilinear;
            row.push(Point3::new(pt.x, pt.y, pt.z));
        }
        control.push(row);
    }
    let weights = vec![vec![1.0; n]; n];
    NurbsSurface::new(3, 3, control, weights, knots.clone(), knots).map_err(|_| {
        KernelError::Degenerate {
            what: "Coons patch NURBS surface construction failed",
        }
    })
}

/// Build a `G^1`-continuous bicubic Hermite Coons-Gregory `NurbsSurface` from 4 oriented boundary
/// curves `(c_u0: v=0, c_v1: u=1, c_u1: v=1, c_v0: u=0)`, outer ribbon cross-boundary tangents
/// `t_u0` and `t_v1`, and central normal `n_c` at `P_c`.
fn g1_hermite_coons_patch(
    curves: &[(CurveDef, Sense); 4],
    t_u0: Vector3,
    t_v1: Vector3,
    _n_c: Vector3,
    _tolerance: Tolerance,
) -> Result<NurbsSurface, KernelError> {
    let spans = 4usize;
    let n = spans + 3;
    let knots = uniform_cubic_knots(spans);
    let greville: Vec<f64> = (0..n)
        .map(|i| (knots[i + 1] + knots[i + 2] + knots[i + 3]) / 3.0)
        .collect();

    let eval_c = |idx: usize, t: f64| -> Vector3 {
        let (ref c, s) = curves[idx];
        let u = if idx == 3 { 1.0 - t } else { t };
        Vector3::from(eval_oriented_curve(c, s, u))
    };
    let deriv_c = |idx: usize, t: f64| -> Vector3 {
        let h = 1e-4;
        let t0 = (t - h).max(0.0);
        let t1 = (t + h).min(1.0);
        (eval_c(idx, t1) - eval_c(idx, t0)) * (1.0 / (t1 - t0).max(1e-9))
    };

    let p00 = eval_c(0, 0.0);
    let p10 = eval_c(0, 1.0);
    let p11 = eval_c(1, 1.0);
    let p01 = eval_c(3, 1.0);

    let l_v = 0.5 * ((p00 - p01).length() + (p10 - p11).length());
    let l_u = 0.5 * ((p00 - p10).length() + (p01 - p11).length());

    // Cross-boundary derivative functions on the 4 edges:
    // v=0 (u in [0,1]): blends from spoke tangent at u=0 to -c1'(0) at u=1, weighted by t_u0.
    let dv_0 = |u: f64| -> Vector3 {
        let d_start = deriv_c(3, 0.0);
        let d_end = deriv_c(1, 0.0);
        let t_mid = t_u0 * l_v;
        let b0 = (1.0 - u) * (1.0 - u);
        let b1 = 2.0 * u * (1.0 - u);
        let b2 = u * u;
        d_start * b0 + t_mid * b1 + d_end * b2
    };
    // v=1 (u in [0,1]): spoke tangent at P_c (u=0) to -t_v1 at M_{i+1} (u=1).
    let dv_1 = |u: f64| -> Vector3 {
        let d_start = deriv_c(3, 1.0);
        let d_end = deriv_c(1, 1.0);
        d_start * (1.0 - u) + d_end * u
    };
    // u=0 (v in [0,1]): along spoke S_i from M_i to P_c; cross-tangent in plane ⊥ n_c at P_c.
    let du_0 = |v: f64| -> Vector3 {
        let d_start = deriv_c(0, 0.0);
        let d_end = deriv_c(2, 0.0);
        d_start * (1.0 - v) + d_end * v
    };
    // u=1 (v in [0,1]): along C_{i+1,0} from V_{i+1} to M_{i+1}; cross-tangent blends to -t_v1.
    let du_1 = |v: f64| -> Vector3 {
        let d_start = deriv_c(0, 1.0);
        let d_end = deriv_c(2, 1.0);
        let t_mid = t_v1 * (-l_u);
        let b0 = (1.0 - v) * (1.0 - v);
        let b1 = 2.0 * v * (1.0 - v);
        let b2 = v * v;
        d_start * b0 + t_mid * b1 + d_end * b2
    };

    let h0 = |t: f64| -> f64 { 2.0 * t * t * t - 3.0 * t * t + 1.0 };
    let h1 = |t: f64| -> f64 { -2.0 * t * t * t + 3.0 * t * t };
    let m0 = |t: f64| -> f64 { t * t * t - 2.0 * t * t + t };
    let m1 = |t: f64| -> f64 { t * t * t - t * t };

    let eval_hermite = |u: f64, v: f64| -> Point3 {
        let ru = eval_c(0, u) * h0(v) + eval_c(2, u) * h1(v) + dv_0(u) * m0(v) + dv_1(u) * m1(v);
        let rv = eval_c(3, v) * h0(u) + eval_c(1, v) * h1(u) + du_0(v) * m0(u) + du_1(v) * m1(u);
        // Bilinear + Hermite corner correction
        let d00_u = deriv_c(0, 0.0);
        let d10_u = deriv_c(0, 1.0);
        let d01_u = deriv_c(2, 0.0);
        let d11_u = deriv_c(2, 1.0);
        let t_u = (p00 * h0(u) + p10 * h1(u) + d00_u * m0(u) + d10_u * m1(u)) * h0(v)
            + (p01 * h0(u) + p11 * h1(u) + d01_u * m0(u) + d11_u * m1(u)) * h1(v)
            + (deriv_c(3, 0.0) * h0(u) + deriv_c(1, 0.0) * h1(u)) * m0(v)
            + (deriv_c(3, 1.0) * h0(u) + deriv_c(1, 1.0) * h1(u)) * m1(v);
        let pt = ru + rv - t_u;
        Point3::new(pt.x, pt.y, pt.z)
    };

    // Fit u-curves for each Greville v_j, then fit v-columns of control points.
    let mut u_rows = Vec::with_capacity(n);
    for &gv in &greville {
        u_rows.push(fit_uniform_cubic(|u| eval_hermite(u, gv), spans)?);
    }
    let mut control = vec![vec![Point3::new(0.0, 0.0, 0.0); n]; n];
    // Solve v-interpolation directly from `u_rows[j][i]` at `greville[j]` using the same cubic matrix:
    let mut mat = vec![vec![0.0; n + 3 * n]; n];
    for (row, &gv) in greville.iter().enumerate() {
        let b = cubic_bspline_basis(&knots, n, gv);
        mat[row][..n].copy_from_slice(&b[..n]);
        for i in 0..n {
            let pt = u_rows[row][i];
            mat[row][n + 3 * i] = pt.x;
            mat[row][n + 3 * i + 1] = pt.y;
            mat[row][n + 3 * i + 2] = pt.z;
        }
    }
    let total_cols = n + 3 * n;
    for col in 0..n {
        let pivot = (col..n)
            .max_by(|a, b| mat[*a][col].abs().total_cmp(&mat[*b][col].abs()))
            .ok_or(KernelError::Degenerate {
                what: "singular G1 patch interpolation matrix",
            })?;
        if mat[pivot][col].abs() <= 1e-14 {
            return Err(KernelError::Degenerate {
                what: "singular G1 patch interpolation matrix",
            });
        }
        mat.swap(col, pivot);
        let diag = mat[col][col];
        for val in &mut mat[col][col..total_cols] {
            *val /= diag;
        }
        for r in 0..n {
            if r == col {
                continue;
            }
            let factor = mat[r][col];
            let (row_r, row_col) = if r < col {
                let (lo, hi) = mat.split_at_mut(col);
                (&mut lo[r], &hi[0])
            } else {
                let (lo, hi) = mat.split_at_mut(r);
                (&mut hi[0], &lo[col])
            };
            for (dst, &src) in row_r[col..total_cols]
                .iter_mut()
                .zip(&row_col[col..total_cols])
            {
                *dst -= factor * src;
            }
        }
    }
    for i in 0..n {
        for j in 0..n {
            control[i][j] = Point3::new(
                mat[j][n + 3 * i],
                mat[j][n + 3 * i + 1],
                mat[j][n + 3 * i + 2],
            );
        }
    }
    let weights = vec![vec![1.0; n]; n];
    NurbsSurface::new(3, 3, control, weights, knots.clone(), knots).map_err(|_| {
        KernelError::Degenerate {
            what: "G1 Hermite Coons patch NURBS surface construction failed",
        }
    })
}

/// Exact rational quadratic-in-v / linear-in-u `NurbsSurface` representing a cylinder strip
/// `(centre, direction, radius)` padded slightly beyond its loop bounds so `tessellate` uses
/// `trimmed_patch_cached` with exact cached edge polylines.
fn exact_cylinder_nurbs_patch(
    centre: Point3,
    direction: Vector3,
    radius: f64,
    loop_: &Loop,
    sink: &Sink,
) -> Result<(NurbsSurface, Domain, SurfaceDef), KernelError> {
    let axis = direction.normalized().ok_or(KernelError::Degenerate {
        what: "cylinder strip direction is zero",
    })?;
    let (right, up) = CurveDef::basis(axis);
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut angles: Vec<f64> = Vec::new();
    for coedge in &loop_.coedges {
        let Some(edge) = sink.edges.iter().find(|e| e.id == coedge.edge) else {
            continue;
        };
        let Some(curve) = sink.curves.get(edge.curve.0) else {
            continue;
        };
        for step in 0..=8 {
            let pt = curve.point_at(step as f64 / 8.0);
            let d = pt - centre;
            let u = d.dot(axis);
            u_min = u_min.min(u);
            u_max = u_max.max(u);
            angles.push(d.dot(up).atan2(d.dot(right)));
        }
    }
    if !u_min.is_finite() || angles.is_empty() {
        return Err(KernelError::Degenerate {
            what: "cylinder strip loop has no samples",
        });
    }
    // Unwrap angles continuously around the first sample
    let base_a = angles[0];
    let mut th_min = base_a;
    let mut th_max = base_a;
    for &a in &angles {
        let mut diff = a - base_a;
        while diff > std::f64::consts::PI {
            diff -= TAU;
        }
        while diff < -std::f64::consts::PI {
            diff += TAU;
        }
        let unwrapped = base_a + diff;
        th_min = th_min.min(unwrapped);
        th_max = th_max.max(unwrapped);
    }
    let u_pad = (u_max - u_min).max(radius) * 0.05;
    let th_pad = (th_max - th_min).max(0.1) * 0.05;
    exact_cylinder_nurbs_from_bounds(
        centre,
        axis,
        radius,
        u_min - u_pad,
        u_max + u_pad,
        th_min - th_pad,
        th_max + th_pad,
    )
}

fn exact_cylinder_nurbs_from_bounds(
    centre: Point3,
    axis: Vector3,
    radius: f64,
    u0: f64,
    u1: f64,
    th0: f64,
    th1: f64,
) -> Result<(NurbsSurface, Domain, SurfaceDef), KernelError> {
    let (right, up) = CurveDef::basis(axis);
    let span = (th1 - th0).abs().max(1e-6);
    let n_segs = ((span / std::f64::consts::FRAC_PI_2).ceil() as usize).clamp(1, 6);
    let dth = (th1 - th0) / n_segs as f64;
    let w_mid = (0.5 * dth.abs()).cos().max(1e-4);
    let r_mid = radius / w_mid;
    let p = |u: f64, th: f64, r: f64| -> Point3 {
        let (s, c) = th.sin_cos();
        centre + axis * u + (right * c + up * s) * r
    };
    let n_v = 2 * n_segs + 1;
    let mut row0 = Vec::with_capacity(n_v);
    let mut row1 = Vec::with_capacity(n_v);
    let mut w_row = Vec::with_capacity(n_v);
    for seg in 0..n_segs {
        let a0 = th0 + dth * seg as f64;
        let a_mid = a0 + 0.5 * dth;
        if seg == 0 {
            row0.push(p(u0, a0, radius));
            row1.push(p(u1, a0, radius));
            w_row.push(1.0);
        }
        row0.push(p(u0, a_mid, r_mid));
        row1.push(p(u1, a_mid, r_mid));
        w_row.push(w_mid);
        let a1 = th0 + dth * (seg + 1) as f64;
        row0.push(p(u0, a1, radius));
        row1.push(p(u1, a1, radius));
        w_row.push(1.0);
    }
    let knots_u = vec![0.0, 0.0, 1.0, 1.0];
    let mut knots_v = Vec::with_capacity(n_v + 3);
    knots_v.extend(std::iter::repeat_n(0.0, 3));
    for seg in 1..n_segs {
        let kv = seg as f64 / n_segs as f64;
        knots_v.push(kv);
        knots_v.push(kv);
    }
    knots_v.extend(std::iter::repeat_n(1.0, 3));
    let nurbs = NurbsSurface::new(
        1,
        2,
        vec![row0, row1],
        vec![w_row.clone(), w_row],
        knots_u,
        knots_v,
    )
    .map_err(|_| KernelError::Degenerate {
        what: "cylinder NURBS strip construction failed",
    })?;
    let dom = Domain::new(0.0, 1.0, 0.0, 1.0);
    let surf = SurfaceDef::Nurbs(Box::new(nurbs.clone()));
    Ok((nurbs, dom, surf))
}

/// Split `seam_edge` in each non-affected `far_face` referenced by `model.tangent_caps`, and
/// promote a split analytic cylinder to an exact rational NURBS cylinder patch so `tessellate`
/// preserves the intermediate split vertex watertightly.
fn split_tangent_seam_faces(
    body: &Body,
    occupants: &mut [Vec<Face>],
    cutter: &mut Cutter<'_>,
    model: &Model,
    tolerance: Tolerance,
) -> Result<(), KernelError> {
    use crate::surface_eval::SurfaceEval;
    for shell in occupants.iter_mut() {
        for face in shell.iter_mut() {
            if model.affected.contains(&face.id.value()) {
                continue;
            }
            let matching_caps: Vec<(EntityId, TangentCap)> = model
                .tangent_caps
                .iter()
                .filter(|(_, cap)| cap.far_face == face.id)
                .map(|(&v, &cap)| (v, cap))
                .collect();
            if matching_caps.is_empty() {
                continue;
            }
            for loop_ in &mut face.loops {
                let mut new_coedges = Vec::with_capacity(loop_.coedges.len() + matching_caps.len());
                for coedge in &loop_.coedges {
                    let Some(orig_edge) = body.edge(coedge.edge) else {
                        new_coedges.push(coedge.clone());
                        continue;
                    };
                    let (orig_start, orig_end) = directed(orig_edge, coedge.sense);
                    let start_cap = matching_caps
                        .iter()
                        .find(|&&(v, cap)| v == orig_start && cap.seam_edge == coedge.edge)
                        .copied();
                    let end_cap = matching_caps
                        .iter()
                        .find(|&&(v, cap)| v == orig_end && cap.seam_edge == coedge.edge)
                        .copied();
                    if start_cap.is_none() && end_cap.is_none() {
                        new_coedges.push(coedge.clone());
                        continue;
                    }
                    if let Some((v, cap)) = start_cap {
                        let key = Piece::CapLeg {
                            vertex: v.value(),
                            side: cap.tangent_side as u8,
                        };
                        let side_face =
                            cutter.plans[cutter.crossing(v)?].sides[cap.tangent_side].face;
                        let anchor_pt = cutter.anchor(side_face, v)?;
                        let anchor_v = cutter.sink.vertex_at(anchor_pt);
                        let (leg_edge, leg_sense) = cutter.use_piece(key, v, anchor_v)?;
                        new_coedges.push(Coedge {
                            edge: leg_edge,
                            sense: leg_sense,
                            pcurve: None,
                        });
                    }
                    new_coedges.push(Coedge {
                        edge: coedge.edge,
                        sense: coedge.sense,
                        pcurve: None,
                    });
                    if let Some((v, cap)) = end_cap {
                        let key = Piece::CapLeg {
                            vertex: v.value(),
                            side: cap.tangent_side as u8,
                        };
                        let side_face =
                            cutter.plans[cutter.crossing(v)?].sides[cap.tangent_side].face;
                        let anchor_pt = cutter.anchor(side_face, v)?;
                        let anchor_v = cutter.sink.vertex_at(anchor_pt);
                        let (leg_edge, leg_sense) = cutter.use_piece(key, anchor_v, v)?;
                        new_coedges.push(Coedge {
                            edge: leg_edge,
                            sense: leg_sense,
                            pcurve: None,
                        });
                    }
                }
                loop_.coedges = new_coedges;
            }
            if let Some(&SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            }) = cutter.sink.surfaces.get(face.surface.0)
                && let Some(outer) = face.loops.first()
                && let Some(axis_u) = axis.normalized()
                && let Ok((_, dom, surf_def)) =
                    exact_cylinder_nurbs_patch(origin, axis_u, radius, outer, &cutter.sink)
            {
                let mid = surf_def.eval(0.5 * (dom.u0 + dom.u1), 0.5 * (dom.v0 + dom.v1));
                let radial = (mid.point - origin) - axis_u * (mid.point - origin).dot(axis_u);
                let orig_outward = match face.sense {
                    Sense::Forward => radial,
                    Sense::Reversed => radial * -1.0,
                };
                face.sense = if mid.normal.dot(orig_outward) >= 0.0 {
                    Sense::Forward
                } else {
                    Sense::Reversed
                };
                face.surface = cutter.sink.push_surface(surf_def.clone());
                face.domain = Some(dom);
                for loop_ in &mut face.loops {
                    for coedge in &mut loop_.coedges {
                        if let Some(edge) = cutter.sink.edges.iter().find(|e| e.id == coedge.edge)
                            && let Some(curve) = cutter.sink.curves.get(edge.curve.0)
                        {
                            let pc = parting::PartingContext::project_curve_pcurve(
                                &surf_def,
                                Some(dom),
                                curve,
                                tolerance,
                            );
                            coedge.pcurve = pc.filter(|p| {
                                crate::pcurve::agrees(&surf_def, curve, p, edge.tolerance.linear)
                            });
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The rim: a circular edge between a plane and a coaxial cylinder.
// ---------------------------------------------------------------------------------------------

/// Blend every named circular rim, one after another, on the body as it evolves.
///
/// A plate with a hole has two rims on one bore, and they are independent: each is its own surgery
/// on a body that is already valid, so the second is asked the same question of the first's answer.
fn rims(
    body: &Body,
    edges: &[EntityId],
    shape: Shape,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let mut current = body.clone();
    let mut journal = TopologyJournal::default();
    let mut handled: BTreeSet<u64> = BTreeSet::new();
    for &edge in edges {
        if !handled.insert(edge.value()) {
            continue;
        }
        // If a previous rim surgery merged a split circular rim, this edge may already be gone.
        if current.edge(edge).is_none() {
            continue;
        }
        let one = match current
            .edge(edge)
            .and_then(|found| current.curve(found.curve))
        {
            Some(CurveDef::Ellipse { .. }) => ellipse_rim(&current, edge, shape, tolerance)?,
            _ => {
                // If this circular edge is a partial arc of a split circular rim, collect all
                // sibling arcs on the same circle so they are blended as one closed rim.
                let group = split_circle_group(&current, edge);
                for &member in &group {
                    handled.insert(member.value());
                }
                let idx = current.index();
                let group_faces: BTreeSet<u64> = group
                    .iter()
                    .flat_map(|eid| idx.faces_of_edge(*eid).iter().map(|f| f.value()))
                    .collect();
                let mut has_plane = false;
                let mut has_sphere = false;
                let mut cylinder_count = 0usize;
                let mut other_count = 0usize;
                for fid_val in &group_faces {
                    if let Some(face) = find_face(&current, EntityId::new(*fid_val))
                        && let Some(surf) = current.surface(face.surface)
                    {
                        match surf {
                            SurfaceDef::Plane { .. } => has_plane = true,
                            SurfaceDef::Sphere { .. } => has_sphere = true,
                            SurfaceDef::Cylinder { .. } => cylinder_count += 1,
                            _ => other_count += 1,
                        }
                    }
                }
                if has_plane && has_sphere && cylinder_count == 0 && other_count == 0 {
                    sphere_plane_rim(&current, &group, shape, tolerance)?
                } else {
                    match rim(&current, &group, shape, tolerance) {
                        Ok(res) => res,
                        Err(KernelError::Unsupported { .. })
                            if (group.len() > 1 || cylinder_count > 1)
                                && let Shape::Fillet(radius) = shape =>
                        {
                            multi_ribbon_components_with_continuity(
                                &current,
                                &group,
                                &RadiusLaw::Constant(radius),
                                None,
                                BlendContinuity::G1Circular,
                                tolerance,
                            )?
                        }
                        Err(err) => return Err(err),
                    }
                }
            }
        };
        for change in one.journal.changes() {
            match change.clone() {
                TopologyChange::Created { id } => journal.created(id),
                TopologyChange::Split { from, into } => journal.split(from, into),
                TopologyChange::Merged { from, into } => journal.merged(from, into),
                TopologyChange::Deleted { id } => journal.deleted(id),
            }
        }
        current = one.body;
    }
    Ok(BlendResult {
        body: current,
        journal,
    })
}

/// Collect all edges in `body` that belong to the same circular rim as `seed`.
fn split_circle_group(body: &Body, seed: EntityId) -> Vec<EntityId> {
    let Some(seed_edge) = body.edge(seed) else {
        return vec![seed];
    };
    let Some(CurveDef::Circle {
        centre,
        normal,
        radius,
        span,
        ..
    }) = body.curve(seed_edge.curve).cloned()
    else {
        return vec![seed];
    };
    if (span.abs() - TAU).abs() <= 1e-9 {
        return vec![seed];
    }
    let Some(seed_n) = normal.normalized() else {
        return vec![seed];
    };
    let index = body.index();
    let mut seed_faces = index.faces_of_edge(seed).to_vec();
    seed_faces.sort_by_key(|f| f.value());
    let mut group = Vec::new();
    for edge in &body.edges {
        let Some(CurveDef::Circle {
            centre: c2,
            normal: n2,
            radius: r2,
            ..
        }) = body.curve(edge.curve)
        else {
            continue;
        };
        let Some(n2) = n2.normalized() else {
            continue;
        };
        if c2.distance(centre) > 1e-6 * (1.0 + radius)
            || (r2 - radius).abs() > 1e-6 * (1.0 + radius)
            || n2.dot(seed_n).abs() < 1.0 - 1e-6
        {
            continue;
        }
        let mut faces = index.faces_of_edge(edge.id).to_vec();
        faces.sort_by_key(|f| f.value());
        if faces == seed_faces {
            group.push(edge.id);
        }
    }
    let span_sum: f64 = group
        .iter()
        .filter_map(|eid| body.edge(*eid).and_then(|e| body.curve(e.curve)))
        .filter_map(|c| match c {
            CurveDef::Circle { span, .. } => Some(span.abs()),
            _ => None,
        })
        .sum();
    if (span_sum - TAU).abs() > 1e-6 {
        // Also check sibling arcs on the same circle sharing at least one common face
        // (for example a circular rim along a cylinder wall split into two coaxial half-cylinders).
        let mut shared_plane_group = Vec::new();
        for edge in &body.edges {
            let Some(CurveDef::Circle {
                centre: c2,
                normal: n2,
                radius: r2,
                ..
            }) = body.curve(edge.curve)
            else {
                continue;
            };
            let Some(n2) = n2.normalized() else {
                continue;
            };
            if c2.distance(centre) > 1e-6 * (1.0 + radius)
                || (r2 - radius).abs() > 1e-6 * (1.0 + radius)
                || n2.dot(seed_n).abs() < 1.0 - 1e-6
            {
                continue;
            }
            let faces = index.faces_of_edge(edge.id);
            if faces.iter().any(|f| seed_faces.contains(f)) {
                shared_plane_group.push(edge.id);
            }
        }
        let shared_span: f64 = shared_plane_group
            .iter()
            .filter_map(|eid| body.edge(*eid).and_then(|e| body.curve(e.curve)))
            .filter_map(|c| match c {
                CurveDef::Circle { span, .. } => Some(span.abs()),
                _ => None,
            })
            .sum();
        if (shared_span - TAU).abs() <= 1e-6 {
            return shared_plane_group;
        }
    }
    if group.is_empty() { vec![seed] } else { group }
}

/// One circular rim (whole circle or split into arcs) between a plane and a coaxial cylinder.
fn rim(
    body: &Body,
    group: &[EntityId],
    shape: Shape,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let id = group[0];
    let size = shape.size();
    let index = body.index();
    let Some(edge) = body.edge(id) else {
        return Err(KernelError::Degenerate {
            what: "the blend names an edge this body does not have",
        });
    };
    let Some(CurveDef::Circle {
        centre,
        normal,
        radius: rim_radius,
        start,
        span,
    }) = body.curve(edge.curve).cloned()
    else {
        return Err(refuse("a rim is a circular edge, and this one is not"));
    };
    let total_span: f64 = group
        .iter()
        .filter_map(|eid| body.edge(*eid).and_then(|e| body.curve(e.curve)))
        .filter_map(|c| match c {
            CurveDef::Circle { span, .. } => Some(span.abs()),
            _ => None,
        })
        .sum();
    if (total_span - TAU).abs() > 1e-6 {
        return Err(refuse(
            "a rim is a whole circle; a partial arc meeting a plane is outside this closure",
        ));
    }
    let old_vertices: BTreeSet<u64> = group
        .iter()
        .filter_map(|eid| body.edge(*eid))
        .flat_map(|e| e.vertices.into_iter())
        .map(|v| v.value())
        .collect();
    let old_vertex = edge.vertices[0];
    let mut plane: Option<(&Face, Point3, Vector3)> = None;
    let mut walls: Vec<(&Face, Point3, Vector3, f64)> = Vec::new();
    let mut wall_seen: BTreeSet<u64> = BTreeSet::new();
    for &gid in group {
        let faces = index.faces_of_edge(gid);
        if faces.len() != 2 {
            return Err(refuse(format!(
                "a solid's edge Edge({}) is bounded by exactly two faces, and this one has {}",
                gid.value(),
                faces.len()
            )));
        }
        for &face in faces {
            let Some(found) = find_face(body, face) else {
                return Err(KernelError::Degenerate {
                    what: "the edge names a face this body does not have",
                });
            };
            match body.surface(found.surface) {
                Some(SurfaceDef::Plane { origin, normal }) => {
                    if let Some((prev_p, _, _)) = plane {
                        if prev_p.id != found.id {
                            return Err(refuse(
                                "a circular rim is blended against a single plane face",
                            ));
                        }
                    } else {
                        plane = Some((found, *origin, *normal));
                    }
                }
                Some(SurfaceDef::Cylinder {
                    origin,
                    axis,
                    radius: stated,
                }) => {
                    if wall_seen.insert(found.id.value()) {
                        walls.push((found, *origin, *axis, *stated));
                    }
                }
                _ => {
                    return Err(refuse(
                        "a circular rim is blended between a plane and a cylinder, and these \
                         faces are not",
                    ));
                }
            }
        }
    }
    let Some((plane_face, plane_origin, plane_normal)) = plane else {
        return Err(refuse(
            "a circular rim is blended between a plane and a cylinder, and these faces are not",
        ));
    };
    let Some(&(wall_face, wall_origin, wall_axis, wall_radius)) = walls.first() else {
        return Err(refuse(
            "a circular rim is blended between a plane and a cylinder, and these faces are not",
        ));
    };
    let Some(axis) = wall_axis.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the cylinder beside the rim states no axis",
        });
    };
    let Some(circle_normal) = normal.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the rim states no plane",
        });
    };
    let Some(plane_normal) = plane_normal.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the plane beside the rim states no normal",
        });
    };
    let ang_tol = tolerance.angular.max(1e-5);
    let len_tol = tolerance.linear.max(1e-5) * (1.0 + wall_radius);
    for &(wf, wo, wa, wr) in &walls {
        let Some(wa_u) = wa.normalized() else {
            return Err(KernelError::Degenerate {
                what: "the cylinder beside the rim states no axis",
            });
        };
        let off = wo - wall_origin;
        let off_perp = (off - axis * off.dot(axis)).length();
        if wf.sense != wall_face.sense
            || (wr - wall_radius).abs() > len_tol
            || wa_u.dot(axis).abs() < 1.0 - ang_tol
            || off_perp > len_tol
        {
            return Err(refuse(
                "split cylinder walls beside a circular rim must lie on one coaxial cylinder",
            ));
        }
    }
    if (axis.dot(circle_normal).abs() - 1.0).abs() > ang_tol
        || (wall_radius - rim_radius).abs() > len_tol
    {
        return Err(refuse(
            "a rim is blended where the circle is the cylinder's own wall meeting the plane",
        ));
    }
    if plane_normal.dot(axis).abs() < 1.0 - ang_tol {
        return Err(refuse(
            "the plane a rim is blended against is not square to the cylinder's axis",
        ));
    }
    let radial = centre - wall_origin;
    let along = radial.dot(axis);
    if (radial - axis * along).length() > len_tol {
        return Err(refuse(
            "the rim and the cylinder beside it are not about one axis",
        ));
    }
    // Snap the rim centre to the cylinder axis and the plane so post-boolean fitted circles
    // produce exact analytic trim circles on both support surfaces.
    let rim_radius = wall_radius;
    let circle_normal = axis;
    let centre = wall_origin + axis * along;
    let plane_outward = match plane_face.sense {
        Sense::Forward => plane_normal,
        Sense::Reversed => plane_normal * -1.0,
    };
    // Which side of the wall the material is on, and with it which way the ball stands.
    let wall_side = match wall_face.sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    // The wall runs away from the rim on one side of the plane, and that side is where its material
    // is. A rim whose wall leaves on the plane's own outward side is an inside corner and gains
    // material; one whose wall leaves on the material's side is a convex rim and loses it. Reading
    // it from the wall's extent, not from a loop's winding, is the same rule the straight edges use.
    let mut reach = 0.0f64;
    for &(wf, _, _, _) in &walls {
        for loop_ in &wf.loops {
            for coedge in &loop_.coedges {
                let Some(other) = body.edge(coedge.edge) else {
                    continue;
                };
                for vertex in other.vertices {
                    if let Some(found) = body.vertex(vertex) {
                        let offset = (found.point - centre).dot(axis);
                        if offset.abs() > reach.abs() {
                            reach = offset;
                        }
                    }
                }
            }
        }
    }
    if reach == 0.0 {
        return Err(refuse(
            "the wall beside the rim states no height to stand on",
        ));
    }
    let convex = (axis * reach.signum()).dot(plane_outward) < 0.0;
    let sign = if convex { -1.0 } else { 1.0 };
    let plane_side = plane_outward.dot(axis);
    // The ball (or chamfer): `size` from the plane and `size` from the wall, on the material's
    // side of a convex rim and in the notch of a concave one. `height` is measured along `axis`
    // from the rim's own circle, `ball_radius` from the axis.
    let height = sign * size * plane_side;
    let ball_radius = rim_radius + sign * size * wall_side;
    if !(ball_radius.is_finite() && ball_radius > tolerance.linear) {
        return Err(refuse(
            "the radius is wider than the rim it would blend, so no rim is left to trim",
        ));
    }
    // The blend has to fit the faces it lands on, or it would cut past their own far boundaries:
    // the wall's other rim is `reach` away, and the plane's own boundary is only as wide as its
    // face. Both are stated here rather than discovered as a self-crossing face later.
    if size >= reach.abs() - tolerance.linear {
        return Err(refuse(
            "the radius reaches the far end of the wall it would trim, so the rim has no room for \
             a blend",
        ));
    }
    let torus_centre = centre + axis * height;
    let (right, up) = CurveDef::basis(circle_normal);
    let old_point =
        body.vertex(old_vertex)
            .map(|found| found.point)
            .ok_or(KernelError::Degenerate {
                what: "the rim names a corner the body does not have",
            })?;
    let offset = old_point - centre;
    let seam = offset.dot(up).atan2(offset.dot(right));
    let place = |at: f64, reach: f64, height: f64| -> Point3 {
        centre + (right * at.cos() + up * at.sin()) * reach + axis * height
    };
    if let Some(plane_frame) = frame_of(body, plane_face.id) {
        let slack = tolerance.linear * 32.0;
        for step in 0..16 {
            let at = TAU * step as f64 / 16.0;
            let probe = centre + (right * at.cos() + up * at.sin()) * ball_radius;
            if !inside_face(body, plane_face.id, plane_frame, probe, slack) {
                return Err(refuse(
                    "the rim's blend would run past the boundary of the plane it lands on, so the \
                     face it leaves is not the shape asked for",
                ));
            }
        }
    }
    let wall_vertex = place(seam, rim_radius, height);
    let plane_vertex = place(seam, ball_radius, 0.0);
    let group_set: BTreeSet<u64> = group.iter().map(|eid| eid.value()).collect();
    let multi_wall_rim = walls.len() > 1;
    if old_vertices.len() > 1 {
        let mut attached: BTreeSet<u64> = BTreeSet::new();
        for edge in &body.edges {
            if group_set.contains(&edge.id.value()) {
                continue;
            }
            let touches_old = edge
                .vertices
                .iter()
                .any(|v| old_vertices.contains(&v.value()));
            if !touches_old {
                continue;
            }
            if multi_wall_rim {
                let edge_faces = index.faces_of_edge(edge.id);
                if edge_faces.is_empty()
                    || !edge_faces.iter().all(|f| wall_seen.contains(&f.value()))
                {
                    return Err(refuse(
                        "a split circular rim with surviving non-cylinder edges is outside this \
                         closure",
                    ));
                }
            } else {
                for v in edge.vertices {
                    if old_vertices.contains(&v.value()) {
                        attached.insert(v.value());
                    }
                }
            }
        }
        if !multi_wall_rim
            && (attached.len() > 1 || attached.iter().any(|v| *v != old_vertex.value()))
        {
            return Err(refuse(
                "a split circular rim with surviving edges at multiple vertices is outside this \
                 closure",
            ));
        }
    }
    let full_span = if span >= 0.0 { TAU } else { -TAU };

    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        vertices: body
            .vertices
            .iter()
            .filter(|vertex| !old_vertices.contains(&vertex.id.value()))
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|found| !group_set.contains(&found.id.value()))
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };
    let (surface, blend_sense, domain) = match shape {
        Shape::Fillet(radius) => {
            // The tube's quarter, from the wall's tangency round to the plane's.
            let tube = |point: Point3| -> f64 {
                let offset = point - torus_centre;
                let axial = offset.dot(axis);
                let across = (offset - axis * axial).length();
                axial.atan2(across - ball_radius)
            };
            let from_wall = tube(place(0.0, rim_radius, height));
            let to_plane = tube(place(0.0, ball_radius, 0.0));
            let mut turn = to_plane - from_wall;
            while turn > std::f64::consts::PI {
                turn -= TAU;
            }
            while turn <= -std::f64::consts::PI {
                turn += TAU;
            }
            let domain = Domain::new(
                0.0,
                TAU,
                from_wall.min(from_wall + turn),
                from_wall.max(from_wall + turn),
            );
            let surface =
                sink.push_surface(SurfaceDef::torus(torus_centre, axis, ball_radius, radius));
            let sense = if convex {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            (surface, sense, domain)
        }
        Shape::Chamfer(_)
        | Shape::ChamferAsymmetric { .. }
        | Shape::ChamferDistanceAngle { .. } => {
            let cone_axis = axis * (-(height.signum()) * (ball_radius - rim_radius).signum());
            let apex = centre + cone_axis * (-ball_radius);
            let domain = Domain::new(
                0.0,
                TAU,
                rim_radius.min(ball_radius),
                rim_radius.max(ball_radius),
            );
            let surface = sink.push_surface(SurfaceDef::Cone {
                apex,
                axis: cone_axis,
                slope: 1.0,
            });
            (surface, wall_face.sense, domain)
        }
    };
    let mut occupants: Vec<Vec<Face>> = vec![Vec::new(); body.shells.len()];
    let mut blend_shell = 0usize;
    if !multi_wall_rim {
        let wall_id = sink.vertex_at(wall_vertex);
        let plane_id = sink.vertex_at(plane_vertex);
        let wall_circle = sink.push_edge(
            CurveDef::Circle {
                centre: torus_centre,
                normal: circle_normal,
                radius: rim_radius,
                start,
                span: full_span,
            },
            [wall_id, wall_id],
        );
        let plane_circle = sink.push_edge(
            CurveDef::Circle {
                centre,
                normal: circle_normal,
                radius: ball_radius,
                start,
                span: full_span,
            },
            [plane_id, plane_id],
        );
        let mut wall_sense = Sense::Forward;
        let mut plane_sense = Sense::Forward;
        for (index, shell) in body.shells.iter().enumerate() {
            let occupants = &mut occupants[index];
            for face in &shell.faces {
                if face.id != wall_face.id && face.id != plane_face.id {
                    occupants.push(face.clone());
                    continue;
                }
                blend_shell = index;
                let (rim_edge, target) = if face.id == wall_face.id {
                    (wall_circle, wall_id)
                } else {
                    (plane_circle, plane_id)
                };
                let mut loops = Vec::new();
                for loop_ in &face.loops {
                    let mut coedges = Vec::new();
                    let mut inserted_rim = false;
                    for coedge in &loop_.coedges {
                        if group_set.contains(&coedge.edge.value()) {
                            if !inserted_rim {
                                inserted_rim = true;
                                let arc_span_sign = match body
                                    .edge(coedge.edge)
                                    .and_then(|e| body.curve(e.curve))
                                {
                                    Some(CurveDef::Circle { span: s, .. }) => s.signum(),
                                    _ => full_span.signum(),
                                };
                                let effective_sense = if arc_span_sign * full_span.signum() < 0.0 {
                                    coedge.sense.flipped()
                                } else {
                                    coedge.sense
                                };
                                if face.id == wall_face.id {
                                    wall_sense = effective_sense;
                                } else {
                                    plane_sense = effective_sense;
                                }
                                coedges.push(Coedge {
                                    edge: rim_edge,
                                    sense: effective_sense,
                                    pcurve: None,
                                });
                            }
                            continue;
                        }
                        let Some(other) = body.edge(coedge.edge) else {
                            continue;
                        };
                        if !other
                            .vertices
                            .iter()
                            .any(|v| old_vertices.contains(&v.value()))
                        {
                            coedges.push(coedge.clone());
                            continue;
                        }
                        let (from, to) = directed(other, coedge.sense);
                        let (edge, sense) = if old_vertices.contains(&to.value())
                            && old_vertices.contains(&from.value())
                        {
                            continue;
                        } else if old_vertices.contains(&to.value()) {
                            edge_between(&mut sink, from, target)?
                        } else {
                            edge_between(&mut sink, target, to)?
                        };
                        coedges.push(Coedge {
                            edge,
                            sense,
                            pcurve: None,
                        });
                    }
                    loops.push(Loop {
                        coedges,
                        split: loop_.split,
                        internal: loop_.internal,
                    });
                }
                let face_dom = if face.id == plane_face.id {
                    let frame = Frame::of(plane_origin, plane_normal);
                    frame.and_then(|frame| loop_domain(frame, &loops, &sink))
                } else {
                    face.domain.map(|stated| {
                        if ((along + height) - stated.v1).abs()
                            <= ((along + height) - stated.v0).abs()
                        {
                            Domain::new(stated.u0, stated.u1, stated.v0, along + height)
                        } else {
                            Domain::new(stated.u0, stated.u1, along + height, stated.v1)
                        }
                    })
                };
                occupants.push(Face {
                    id: face.id,
                    surface: face.surface,
                    sense: face.sense,
                    loops,
                    domain: face_dom,
                    tolerance: face.tolerance,
                });
            }
        }
        let band = |edge: EntityId, sense: Sense| Loop {
            coedges: vec![Coedge {
                edge,
                sense,
                pcurve: None,
            }],
            split: None,
            internal: false,
        };
        let blend = Face {
            id: sink.builder.id(),
            surface,
            sense: blend_sense,
            loops: vec![
                band(wall_circle, wall_sense.flipped()),
                band(plane_circle, plane_sense.flipped()),
            ],
            domain: Some(domain),
            tolerance,
        };
        if let Some(shell) = occupants.get_mut(blend_shell) {
            shell.push(blend);
        }
    } else {
        let mut v_map: BTreeMap<u64, (EntityId, EntityId, EntityId, Point3)> = BTreeMap::new();
        for &vid_u64 in &old_vertices {
            let old_pt = body.vertex(EntityId::new(vid_u64)).map(|v| v.point).ok_or(
                KernelError::Degenerate {
                    what: "split rim vertex missing",
                },
            )?;
            let off_v = old_pt - centre;
            let th = off_v.dot(up).atan2(off_v.dot(right));
            let w_pt = place(th, rim_radius, height);
            let p_pt = place(th, ball_radius, 0.0);
            let w_vid = sink.vertex_at(w_pt);
            let p_vid = sink.vertex_at(p_pt);
            let rad_dir = right * th.cos() + up * th.sin();
            let meridian_curve = match shape {
                Shape::Fillet(radius) => {
                    let m_c = torus_centre + rad_dir * ball_radius;
                    let mut m_n = circle_normal.cross(rad_dir).normalized().ok_or(
                        KernelError::Degenerate {
                            what: "degenerate torus meridian normal",
                        },
                    )?;
                    let (mut mr, mut mu) = CurveDef::basis(m_n);
                    let mut aw = (w_pt - m_c).dot(mu).atan2((w_pt - m_c).dot(mr));
                    let mut ap = (p_pt - m_c).dot(mu).atan2((p_pt - m_c).dot(mr));
                    let mut d_a = (ap - aw).rem_euclid(TAU);
                    if d_a > std::f64::consts::PI {
                        m_n = m_n * -1.0;
                        (mr, mu) = CurveDef::basis(m_n);
                        aw = (w_pt - m_c).dot(mu).atan2((w_pt - m_c).dot(mr));
                        ap = (p_pt - m_c).dot(mu).atan2((p_pt - m_c).dot(mr));
                        d_a = (ap - aw).rem_euclid(TAU);
                    }
                    CurveDef::Circle {
                        centre: m_c,
                        normal: m_n,
                        radius,
                        start: aw,
                        span: d_a,
                    }
                }
                Shape::Chamfer(_)
                | Shape::ChamferAsymmetric { .. }
                | Shape::ChamferDistanceAngle { .. } => CurveDef::line(w_pt, p_pt),
            };
            let m_edge = sink.push_edge(meridian_curve, [w_vid, p_vid]);
            v_map.insert(vid_u64, (w_vid, p_vid, m_edge, w_pt));
        }

        struct ArcReplace {
            wall_arc: EntityId,
            plane_arc: EntityId,
            w0: EntityId,
            w1: EntityId,
            m0: EntityId,
            m1: EntityId,
            mid_pt: Point3,
        }
        let mut arc_map: BTreeMap<u64, ArcReplace> = BTreeMap::new();
        for &eid in group {
            let e = body.edge(eid).ok_or(KernelError::Degenerate {
                what: "split rim edge missing",
            })?;
            let Some(CurveDef::Circle {
                normal: en,
                start: es,
                span: esp,
                ..
            }) = body.curve(e.curve).cloned()
            else {
                return Err(refuse("split rim edge is not a circle"));
            };
            let [ev0, ev1] = e.vertices;
            let &(w0, p0, m0, _) = v_map
                .get(&ev0.value())
                .ok_or(KernelError::Degenerate { what: "v0 missing" })?;
            let &(w1, p1, m1, _) = v_map
                .get(&ev1.value())
                .ok_or(KernelError::Degenerate { what: "v1 missing" })?;
            let wall_curve = CurveDef::Circle {
                centre: torus_centre,
                normal: en,
                radius: rim_radius,
                start: es,
                span: esp,
            };
            let mid_pt = wall_curve.point_at(0.5);
            let wall_arc = sink.push_edge(wall_curve, [w0, w1]);
            let plane_arc = sink.push_edge(
                CurveDef::Circle {
                    centre,
                    normal: en,
                    radius: ball_radius,
                    start: es,
                    span: esp,
                },
                [p0, p1],
            );
            arc_map.insert(
                eid.value(),
                ArcReplace {
                    wall_arc,
                    plane_arc,
                    w0,
                    w1,
                    m0,
                    m1,
                    mid_pt,
                },
            );
        }

        let mut wall_senses: BTreeMap<u64, Sense> = BTreeMap::new();
        let mut plane_senses: BTreeMap<u64, Sense> = BTreeMap::new();
        for (index, shell) in body.shells.iter().enumerate() {
            let occupants = &mut occupants[index];
            for face in &shell.faces {
                let is_wall = wall_seen.contains(&face.id.value());
                let is_plane = face.id == plane_face.id;
                if !is_wall && !is_plane {
                    occupants.push(face.clone());
                    continue;
                }
                blend_shell = index;
                let mut loops = Vec::new();
                for loop_ in &face.loops {
                    let mut coedges = Vec::new();
                    for coedge in &loop_.coedges {
                        if let Some(rep) = arc_map.get(&coedge.edge.value()) {
                            let new_edge = if is_wall {
                                wall_senses.insert(coedge.edge.value(), coedge.sense);
                                rep.wall_arc
                            } else {
                                plane_senses.insert(coedge.edge.value(), coedge.sense);
                                rep.plane_arc
                            };
                            coedges.push(Coedge {
                                edge: new_edge,
                                sense: coedge.sense,
                                pcurve: None,
                            });
                            continue;
                        }
                        let Some(other) = body.edge(coedge.edge) else {
                            continue;
                        };
                        if !other
                            .vertices
                            .iter()
                            .any(|v| old_vertices.contains(&v.value()))
                        {
                            coedges.push(coedge.clone());
                            continue;
                        }
                        let (from, to) = directed(other, coedge.sense);
                        let (edge, sense) = if old_vertices.contains(&to.value())
                            && old_vertices.contains(&from.value())
                        {
                            continue;
                        } else if old_vertices.contains(&to.value()) {
                            let target = v_map[&to.value()].0;
                            edge_between(&mut sink, from, target)?
                        } else {
                            let target = v_map[&from.value()].0;
                            edge_between(&mut sink, target, to)?
                        };
                        coedges.push(Coedge {
                            edge,
                            sense,
                            pcurve: None,
                        });
                    }
                    loops.push(Loop {
                        coedges,
                        split: loop_.split,
                        internal: loop_.internal,
                    });
                }
                let face_dom = if is_plane {
                    let frame = Frame::of(plane_origin, plane_normal);
                    frame.and_then(|frame| loop_domain(frame, &loops, &sink))
                } else {
                    face.domain.map(|stated| {
                        if ((along + height) - stated.v1).abs()
                            <= ((along + height) - stated.v0).abs()
                        {
                            Domain::new(stated.u0, stated.u1, stated.v0, along + height)
                        } else {
                            Domain::new(stated.u0, stated.u1, along + height, stated.v1)
                        }
                    })
                };
                occupants.push(Face {
                    id: face.id,
                    surface: face.surface,
                    sense: face.sense,
                    loops,
                    domain: face_dom,
                    tolerance: face.tolerance,
                });
            }
        }
        let mut blend_panels: Vec<Face> = Vec::with_capacity(group.len());
        let pt_ang = |p: Point3| -> f64 {
            let off = p - torus_centre;
            off.dot(up).atan2(off.dot(right))
        };
        for &eid in group {
            let rep = &arc_map[&eid.value()];
            let w_sense = wall_senses[&eid.value()].flipped();
            let p_sense = plane_senses[&eid.value()].flipped();
            let (ws_id, we_id, m_start, m_end) = if w_sense == Sense::Forward {
                (rep.w0, rep.w1, rep.m0, rep.m1)
            } else {
                (rep.w1, rep.w0, rep.m1, rep.m0)
            };
            let p_ws = sink.point_of(ws_id).unwrap_or(rep.mid_pt);
            let p_we = sink.point_of(we_id).unwrap_or(rep.mid_pt);
            let u0 = pt_ang(p_ws);
            let mut du_m = (pt_ang(rep.mid_pt) - u0).rem_euclid(TAU);
            if du_m > std::f64::consts::PI {
                du_m -= TAU;
            }
            let mut du_e = (pt_ang(p_we) - u0).rem_euclid(TAU);
            if du_m >= 0.0 && du_e < 0.0 {
                du_e += TAU;
            } else if du_m < 0.0 && du_e > 0.0 {
                du_e -= TAU;
            } else if du_e.abs() < 1e-6 {
                du_e = if du_m >= 0.0 { TAU } else { -TAU };
            }
            let u1 = u0 + du_e;
            let panel_dom = Domain::new(u0.min(u1), u0.max(u1), domain.v0, domain.v1);
            blend_panels.push(Face {
                id: sink.builder.id(),
                surface,
                sense: blend_sense,
                loops: vec![Loop {
                    coedges: vec![
                        Coedge {
                            edge: rep.wall_arc,
                            sense: w_sense,
                            pcurve: None,
                        },
                        Coedge {
                            edge: m_end,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: rep.plane_arc,
                            sense: p_sense,
                            pcurve: None,
                        },
                        Coedge {
                            edge: m_start,
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                    split: None,
                    internal: false,
                }],
                domain: Some(panel_dom),
                tolerance,
            });
        }
        if let Some(shell) = occupants.get_mut(blend_shell) {
            shell.extend(blend_panels);
        }
    }
    // The seams the blend moved, and the rim it replaced, are gone: an edge the faces no longer
    // state must not stay in the body pointing at a corner that has left it.
    let mut gone: Vec<EntityId> = Vec::new();
    let live: BTreeSet<u64> = occupants
        .iter()
        .flatten()
        .flat_map(|face| face.loops.iter())
        .flat_map(|loop_| loop_.coedges.iter())
        .map(|coedge| coedge.edge.value())
        .collect();
    sink.edges.retain(|edge| {
        if live.contains(&edge.id.value()) {
            true
        } else {
            gone.push(edge.id);
            false
        }
    });
    let mut journal = sink.builder.take_journal().unwrap_or_default();
    for &eid in group {
        journal.deleted(eid);
    }
    for &vid in &old_vertices {
        journal.deleted(EntityId::new(vid));
    }
    for edge in gone {
        journal.deleted(edge);
    }
    let body_id = sink.builder.id();
    let mut out = Body {
        id: body_id,
        kind: BodyKind::Solid,
        sweep: None,
        shells: occupants.into_iter().map(|faces| Shell { faces }).collect(),
        edges: sink.edges,
        vertices: sink.vertices,
        surfaces: sink.surfaces,
        curves: sink.curves,
        tolerance,
    };
    wind_outward(&mut out);
    crate::pcurve::fill_pcurves(&mut out);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(BlendResult { body: out, journal })
}

/// One circular rim (whole circle or split into arcs) between a plane and a sphere.
fn sphere_plane_rim(
    body: &Body,
    group: &[EntityId],
    shape: Shape,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    use crate::surface_eval::SurfaceEval;

    let Shape::Fillet(radius) = shape else {
        return Err(refuse(
            "chamfer along a spherical rim is outside this closure",
        ));
    };
    let id = group[0];
    let index = body.index();
    let Some(edge) = body.edge(id) else {
        return Err(KernelError::Degenerate {
            what: "the blend names an edge this body does not have",
        });
    };
    let Some(CurveDef::Circle {
        centre,
        normal,
        radius: rim_radius,
        start,
        span,
    }) = body.curve(edge.curve).cloned()
    else {
        return Err(refuse("a rim is a circular edge, and this one is not"));
    };
    let total_span: f64 = group
        .iter()
        .filter_map(|eid| body.edge(*eid).and_then(|e| body.curve(e.curve)))
        .filter_map(|c| match c {
            CurveDef::Circle { span, .. } => Some(span.abs()),
            _ => None,
        })
        .sum();
    if (total_span - TAU).abs() > 1e-6 {
        return Err(refuse(
            "a spherical rim is a whole circle; a partial arc meeting a plane is outside this \
             closure",
        ));
    }
    let old_vertices: BTreeSet<u64> = group
        .iter()
        .filter_map(|eid| body.edge(*eid))
        .flat_map(|e| e.vertices.into_iter())
        .map(|v| v.value())
        .collect();
    let old_vertex = edge.vertices[0];
    let faces = index.faces_of_edge(id);
    if faces.len() != 2 {
        return Err(refuse(format!(
            "a solid's edge Edge({}) is bounded by exactly two faces, and this one has {}",
            id.value(),
            faces.len()
        )));
    }
    let mut plane: Option<(&Face, Point3, Vector3)> = None;
    let mut sphere: Option<(&Face, Point3, f64)> = None;
    for &face in faces {
        let Some(found) = find_face(body, face) else {
            return Err(KernelError::Degenerate {
                what: "the edge names a face this body does not have",
            });
        };
        match body.surface(found.surface) {
            Some(SurfaceDef::Plane { origin, normal }) => plane = Some((found, *origin, *normal)),
            Some(SurfaceDef::Sphere {
                centre: sph_c,
                radius: sph_r,
            }) => sphere = Some((found, *sph_c, *sph_r)),
            _ => {
                return Err(refuse(
                    "a spherical rim is blended between a plane and a sphere, and these faces are \
                     not",
                ));
            }
        }
    }
    let (Some((plane_face, plane_origin, plane_normal)), Some((sph_face, sph_c, sph_r))) =
        (plane, sphere)
    else {
        return Err(refuse(
            "a spherical rim is blended between a plane and a sphere, and these faces are not",
        ));
    };
    let Some(plane_normal) = plane_normal.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the plane beside the rim states no normal",
        });
    };
    let Some(circle_normal) = normal.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the rim states no plane",
        });
    };
    let ang_tol = tolerance.angular.max(1e-5);
    let len_tol = tolerance.linear.max(1e-5) * (1.0 + sph_r);
    if (plane_normal.dot(circle_normal).abs() - 1.0).abs() > ang_tol {
        return Err(refuse(
            "the sphere–plane rim circle is not parallel to the plane",
        ));
    }
    let plane_outward = match plane_face.sense {
        Sense::Forward => plane_normal,
        Sense::Reversed => plane_normal * -1.0,
    };
    let sph_side = match sph_face.sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    let axis = plane_outward;
    let radial_offset = centre - sph_c;
    let along = radial_offset.dot(axis);
    if (radial_offset - axis * along).length() > len_tol {
        return Err(refuse(
            "the rim centre does not lie on the sphere normal line through the sphere centre",
        ));
    }
    if ((along * along + rim_radius * rim_radius).sqrt() - sph_r).abs() > len_tol {
        return Err(refuse(
            "the circular rim does not lie on the adjacent sphere surface",
        ));
    }
    let old_point =
        body.vertex(old_vertex)
            .map(|found| found.point)
            .ok_or(KernelError::Degenerate {
                what: "the rim names a corner the body does not have",
            })?;
    let sph_surf = body
        .surface(sph_face.surface)
        .ok_or(KernelError::Degenerate {
            what: "spherical face states no surface",
        })?;
    let sph_dom = sph_face
        .domain
        .or_else(|| parting::PartingContext::face_domain(body, sph_face))
        .unwrap_or(Domain::new(
            0.0,
            TAU,
            -std::f64::consts::FRAC_PI_2,
            std::f64::consts::FRAC_PI_2,
        ));
    let mut best_p_int: Option<(f64, Point3)> = None;
    if sph_face.loops.len() == 1
        && plane_face.loops.len() == 1
        && plane_face.loops[0]
            .coedges
            .iter()
            .all(|c| group.contains(&c.edge))
        && sph_side > 0.0
    {
        let pt = sph_c + plane_outward * (-sph_r);
        let h = (pt - centre).dot(plane_outward).abs();
        if h > tolerance.linear * 64.0 {
            best_p_int = Some((h, pt));
        }
    }
    let pole_eps = (sph_r * 0.05)
        .max(tolerance.linear * 64.0)
        .min(sph_r * 0.25);
    if best_p_int.is_none() {
        for dir_sign in [1.0_f64, -1.0_f64] {
            let dir = plane_outward * dir_sign;
            let (lat_r, lat_u) = CurveDef::basis(dir);
            let candidates = [
                dir,
                (dir * 0.7071067811865475
                    + (lat_r * 0.4_f64.cos() + lat_u * 0.4_f64.sin()) * 0.7071067811865475)
                    .normalized()
                    .unwrap_or(dir),
                (dir * 0.7071067811865475
                    + (lat_r * 2.5_f64.cos() + lat_u * 2.5_f64.sin()) * 0.7071067811865475)
                    .normalized()
                    .unwrap_or(dir),
                (dir * 0.7071067811865475
                    + (lat_r * 4.7_f64.cos() + lat_u * 4.7_f64.sin()) * 0.7071067811865475)
                    .normalized()
                    .unwrap_or(dir),
            ];
            for unit_pt in candidates {
                let pt = sph_c + unit_pt * sph_r;
                let n_out = unit_pt * sph_side;
                let in_side =
                    crate::classify::classify_point(body, pt + n_out * (-pole_eps), tolerance);
                let out_side =
                    crate::classify::classify_point(body, pt + n_out * pole_eps, tolerance);
                if matches!(in_side, Ok(crate::classify::PointLocation::Inside))
                    && matches!(out_side, Ok(crate::classify::PointLocation::Outside))
                {
                    let h = (pt - centre).dot(plane_outward).abs();
                    if best_p_int.is_none_or(|(bh, _)| h > bh) {
                        best_p_int = Some((h, pt));
                    }
                    break;
                }
            }
        }
    }
    if best_p_int.is_none_or(|(h, _)| h <= tolerance.linear * 64.0)
        && sph_face.loops.len() == 1
        && let Some(d) = sph_face.domain
        && (d.v1 - d.v0).abs() > 1e-4
    {
        let pt = sph_surf
            .eval(0.5 * (d.u0 + d.u1), 0.5 * (d.v0 + d.v1))
            .point;
        let h = (pt - centre).dot(plane_outward).abs();
        if h > tolerance.linear * 64.0 {
            best_p_int = Some((h, pt));
        }
    }
    if best_p_int.is_none_or(|(h, _)| h <= tolerance.linear * 64.0) {
        for iu in 1..=5 {
            for iv in 1..=5 {
                let u = sph_dom.u0 + (sph_dom.u1 - sph_dom.u0) * (iu as f64 / 6.0);
                let v = sph_dom.v0 + (sph_dom.v1 - sph_dom.v0) * (iv as f64 / 6.0);
                let pt = sph_surf.eval(u, v).point;
                if point_inside_face_uv(
                    body,
                    sph_face,
                    sph_surf,
                    pt,
                    tolerance.linear * 16.0,
                    tolerance,
                ) {
                    let h = (pt - centre).dot(plane_outward).abs();
                    if best_p_int.is_none_or(|(bh, _)| h > bh) {
                        best_p_int = Some((h, pt));
                    }
                }
            }
        }
    }
    if best_p_int.is_none_or(|(h, _)| h <= tolerance.linear * 64.0)
        && let Some((pt, _)) = crate::classify::sample_interior_point(body, sph_face, tolerance)
    {
        let h = (pt - centre).dot(plane_outward).abs();
        if best_p_int.is_none_or(|(bh, _)| h > bh) {
            best_p_int = Some((h, pt));
        }
    }
    let p_int = best_p_int
        .map(|(_, pt)| pt)
        .or_else(|| {
            sph_face
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .filter_map(|c| body.edge(c.edge))
                .flat_map(|e| e.vertices)
                .filter_map(|vid| body.vertex(vid))
                .map(|v| v.point)
                .max_by(|a, b| {
                    (*a - centre)
                        .dot(plane_outward)
                        .abs()
                        .total_cmp(&(*b - centre).dot(plane_outward).abs())
                })
        })
        .ok_or_else(|| refuse("the spherical face beside the rim states no interior"))?;
    let h_int = (p_int - centre).dot(plane_outward);
    if h_int.abs() <= tolerance.linear {
        return Err(refuse("the spherical face beside the rim has zero span"));
    }
    let n_sph_geom = (old_point - sph_c)
        .normalized()
        .ok_or(KernelError::Degenerate {
            what: "rim point coincides with sphere centre",
        })?;
    let t_pos = (plane_outward - n_sph_geom * plane_outward.dot(n_sph_geom))
        .normalized()
        .ok_or_else(|| refuse("the sphere is tangent to the plane along this rim"))?;
    let inward_sph = if h_int >= 0.0 { t_pos } else { t_pos * -1.0 };
    let convex = inward_sph.dot(plane_outward) < 0.0;
    let sign = if convex { -1.0 } else { 1.0 };

    let d_sph = sph_r + sign * radius * sph_side;
    if !(d_sph.is_finite() && d_sph > tolerance.linear) {
        return Err(refuse(
            "the radius is wider than the spherical face it would blend, so no rim is left to trim",
        ));
    }
    let dz_ball = (plane_origin - sph_c).dot(plane_outward) + sign * radius;
    let r_major_sq = d_sph * d_sph - dz_ball * dz_ball;
    if !(r_major_sq.is_finite() && r_major_sq > tolerance.linear * tolerance.linear) {
        return Err(refuse(
            "the rolling ball cannot bridge the sphere and plane at this radius",
        ));
    }
    let r_major = r_major_sq.sqrt();
    let torus_centre = sph_c + axis * dz_ball;
    let plane_rim_c = torus_centre + axis * (-sign * radius);
    let sph_rim_c = sph_c + axis * (dz_ball * sph_r / d_sph);
    let r_sph_rim = r_major * (sph_r / d_sph);

    let (right, up) = CurveDef::basis(axis);
    let offset_v = old_point - centre;
    let seam = offset_v.dot(up).atan2(offset_v.dot(right));
    let radial_dir = right * seam.cos() + up * seam.sin();
    let sph_vertex = sph_rim_c + radial_dir * r_sph_rim;
    let plane_vertex = plane_rim_c + radial_dir * r_major;

    if let Some(plane_frame) = frame_of(body, plane_face.id) {
        let slack = tolerance.linear * 32.0;
        for step in 0..16 {
            let at = TAU * step as f64 / 16.0;
            let probe = plane_rim_c + (right * at.cos() + up * at.sin()) * r_major;
            if !inside_face(body, plane_face.id, plane_frame, probe, slack) {
                return Err(refuse(
                    "the rim's blend would run past the boundary of the plane it lands on, so the \
                     face it leaves is not the shape asked for",
                ));
            }
        }
    }
    for step in 0..16 {
        let at = TAU * step as f64 / 16.0;
        let probe = sph_rim_c + (right * at.cos() + up * at.sin()) * r_sph_rim;
        let on_sph_cap = if sph_face.loops.len() == 1 {
            (probe - plane_origin).dot(p_int - plane_origin) > 0.0
                && (probe - sph_c).dot(axis).abs() < sph_r - tolerance.linear
        } else {
            point_inside_face_uv(body, sph_face, sph_surf, probe, radius * 0.1, tolerance)
        };
        if !on_sph_cap {
            return Err(refuse(
                "the rim's blend would run past the boundary of the sphere it lands on, so no \
                 face is left to trim",
            ));
        }
    }

    let group_set: BTreeSet<u64> = group.iter().map(|eid| eid.value()).collect();
    if old_vertices.len() > 1 {
        let mut attached: BTreeSet<u64> = BTreeSet::new();
        for edge in &body.edges {
            if group_set.contains(&edge.id.value()) {
                continue;
            }
            for v in edge.vertices {
                if old_vertices.contains(&v.value()) {
                    attached.insert(v.value());
                }
            }
        }
        if attached.len() > 1 || attached.iter().any(|v| *v != old_vertex.value()) {
            return Err(refuse(
                "a split spherical rim with surviving edges at multiple vertices is outside this \
                 closure",
            ));
        }
    }
    let full_span = if span >= 0.0 { TAU } else { -TAU };
    let circ_normal = if circle_normal.dot(axis) >= 0.0 {
        axis
    } else {
        axis * -1.0
    };
    let (c_right, c_up) = CurveDef::basis(circ_normal);
    let c_start = radial_dir.dot(c_up).atan2(radial_dir.dot(c_right));
    let _ = start;

    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        vertices: body
            .vertices
            .iter()
            .filter(|vertex| !old_vertices.contains(&vertex.id.value()))
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|found| !group_set.contains(&found.id.value()))
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };
    let sph_id = sink.vertex_at(sph_vertex);
    let plane_id = sink.vertex_at(plane_vertex);
    let sph_circle = sink.push_edge(
        CurveDef::Circle {
            centre: sph_rim_c,
            normal: circ_normal,
            radius: r_sph_rim,
            start: c_start,
            span: full_span,
        },
        [sph_id, sph_id],
    );
    let plane_circle = sink.push_edge(
        CurveDef::Circle {
            centre: plane_rim_c,
            normal: circ_normal,
            radius: r_major,
            start: c_start,
            span: full_span,
        },
        [plane_id, plane_id],
    );

    let mut sph_sense = Sense::Forward;
    let mut plane_sense = Sense::Forward;
    let mut occupants: Vec<Vec<Face>> = vec![Vec::new(); body.shells.len()];
    let mut blend_shell = 0usize;
    for (index, shell) in body.shells.iter().enumerate() {
        let occupants = &mut occupants[index];
        for face in &shell.faces {
            if face.id != sph_face.id && face.id != plane_face.id {
                occupants.push(face.clone());
                continue;
            }
            blend_shell = index;
            let (rim_edge, target) = if face.id == sph_face.id {
                (sph_circle, sph_id)
            } else {
                (plane_circle, plane_id)
            };
            let mut loops = Vec::new();
            for loop_ in &face.loops {
                let mut coedges = Vec::new();
                let mut inserted_rim = false;
                for coedge in &loop_.coedges {
                    if group_set.contains(&coedge.edge.value()) {
                        if !inserted_rim {
                            inserted_rim = true;
                            let arc_span_sign =
                                match body.edge(coedge.edge).and_then(|e| body.curve(e.curve)) {
                                    Some(CurveDef::Circle { span: s, .. }) => s.signum(),
                                    _ => full_span.signum(),
                                };
                            let effective_sense = if arc_span_sign * full_span.signum() < 0.0 {
                                coedge.sense.flipped()
                            } else {
                                coedge.sense
                            };
                            if face.id == sph_face.id {
                                sph_sense = effective_sense;
                            } else {
                                plane_sense = effective_sense;
                            }
                            coedges.push(Coedge {
                                edge: rim_edge,
                                sense: effective_sense,
                                pcurve: None,
                            });
                        }
                        continue;
                    }
                    let Some(other) = body.edge(coedge.edge) else {
                        continue;
                    };
                    if !other
                        .vertices
                        .iter()
                        .any(|v| old_vertices.contains(&v.value()))
                    {
                        coedges.push(coedge.clone());
                        continue;
                    }
                    let (from, to) = directed(other, coedge.sense);
                    let (edge, sense) = if old_vertices.contains(&to.value())
                        && old_vertices.contains(&from.value())
                    {
                        continue;
                    } else if old_vertices.contains(&to.value()) {
                        edge_between(&mut sink, from, target)?
                    } else {
                        edge_between(&mut sink, target, to)?
                    };
                    coedges.push(Coedge {
                        edge,
                        sense,
                        pcurve: None,
                    });
                }
                loops.push(Loop {
                    coedges,
                    split: loop_.split,
                    internal: loop_.internal,
                });
            }
            let domain = if face.id == plane_face.id {
                Frame::of(plane_origin, plane_normal)
                    .and_then(|frame| loop_domain(frame, &loops, &sink))
            } else {
                None
            };
            occupants.push(Face {
                id: face.id,
                surface: face.surface,
                sense: face.sense,
                loops,
                domain,
                tolerance: face.tolerance,
            });
        }
    }

    let tube = |point: Point3| -> f64 {
        let offset = point - torus_centre;
        let axial = offset.dot(axis);
        let across = (offset - axis * axial).length();
        axial.atan2(across - r_major)
    };
    let from_sph = tube(sph_vertex);
    let to_plane = tube(plane_vertex);
    let mut turn = to_plane - from_sph;
    while turn > std::f64::consts::PI {
        turn -= TAU;
    }
    while turn <= -std::f64::consts::PI {
        turn += TAU;
    }
    let v_lo = from_sph.min(from_sph + turn);
    let v_hi = from_sph.max(from_sph + turn);
    let domain = Domain::new(0.0, TAU, v_lo, v_hi);
    let torus_def = SurfaceDef::torus(torus_centre, axis, r_major, radius);
    let n_torus = torus_def
        .eval(0.0, 0.5 * (v_lo + v_hi))
        .normal
        .normalized()
        .unwrap_or(axis);
    let u0_dir = CurveDef::basis(axis).0;
    let ball_c0 = torus_centre + u0_dir * r_major;
    let q_sph_0 = sph_rim_c + u0_dir * r_sph_rim;
    let q_pln_0 = plane_rim_c + u0_dir * r_major;
    let expected_outward = ((q_sph_0 - ball_c0) + (q_pln_0 - ball_c0)) * (-sign);
    let blend_sense = if n_torus.dot(expected_outward) >= 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };
    let surface = sink.push_surface(torus_def);
    let band = |edge: EntityId, sense: Sense| Loop {
        coedges: vec![Coedge {
            edge,
            sense,
            pcurve: None,
        }],
        split: None,
        internal: false,
    };
    let blend = Face {
        id: sink.builder.id(),
        surface,
        sense: blend_sense,
        loops: vec![
            band(sph_circle, sph_sense.flipped()),
            band(plane_circle, plane_sense.flipped()),
        ],
        domain: Some(domain),
        tolerance,
    };
    if let Some(shell) = occupants.get_mut(blend_shell) {
        shell.push(blend);
    }

    let mut gone: Vec<EntityId> = Vec::new();
    let live: BTreeSet<u64> = occupants
        .iter()
        .flatten()
        .flat_map(|face| face.loops.iter())
        .flat_map(|loop_| loop_.coedges.iter())
        .map(|coedge| coedge.edge.value())
        .collect();
    sink.edges.retain(|edge| {
        if live.contains(&edge.id.value()) {
            true
        } else {
            gone.push(edge.id);
            false
        }
    });
    let mut journal = sink.builder.take_journal().unwrap_or_default();
    for &eid in group {
        journal.deleted(eid);
    }
    for &vid in &old_vertices {
        journal.deleted(EntityId::new(vid));
    }
    for edge in gone {
        journal.deleted(edge);
    }
    let body_id = sink.builder.id();
    let mut out = Body {
        id: body_id,
        kind: BodyKind::Solid,
        sweep: None,
        shells: occupants.into_iter().map(|faces| Shell { faces }).collect(),
        edges: sink.edges,
        vertices: sink.vertices,
        surfaces: sink.surfaces,
        curves: sink.curves,
        tolerance,
    };
    wind_outward(&mut out);
    crate::pcurve::fill_pcurves(&mut out);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(BlendResult { body: out, journal })
}

/// Convert `P(theta) = centre + a * cos(theta) + b * sin(theta)` to a canonical `CurveDef::Ellipse`
/// whose `t = 0.0` lands at `theta = theta_seam`.
fn ellipse_from_trig(
    centre: Point3,
    a: Vector3,
    b: Vector3,
    theta_seam: f64,
    desired_tangent: Vector3,
) -> Option<CurveDef> {
    let two_phi = (2.0 * a.dot(b)).atan2(a.dot(a) - b.dot(b));
    let mut phi = 0.5 * two_phi;
    let mut v1 = a * phi.cos() + b * phi.sin();
    let mut v2 = a * (-phi.sin()) + b * phi.cos();
    if v1.length() < v2.length() {
        phi += std::f64::consts::FRAC_PI_2;
        v1 = a * phi.cos() + b * phi.sin();
        v2 = a * (-phi.sin()) + b * phi.cos();
    }
    let x_axis = v1.normalized()?;
    let major = v1.length();
    let minor = v2.length();
    let normal = v1.cross(v2).normalized()?;
    let y_axis = normal.cross(x_axis);
    let start = theta_seam - phi;
    let tangent0 =
        (x_axis * (-major * start.sin()) + y_axis * (minor * start.cos())).normalized()?;
    let span = if tangent0.dot(desired_tangent) >= 0.0 {
        TAU
    } else {
        -TAU
    };
    Some(CurveDef::Ellipse {
        centre,
        normal,
        x_axis,
        major,
        minor,
        start,
        span,
    })
}

/// One elliptical tilted-cap or flange rim between a plane and a cylinder.
fn ellipse_rim(
    body: &Body,
    id: EntityId,
    shape: Shape,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let size = shape.size();
    let index = body.index();
    let Some(edge) = body.edge(id) else {
        return Err(KernelError::Degenerate {
            what: "the blend names an edge this body does not have",
        });
    };
    let Some(CurveDef::Ellipse {
        centre: rim_centre,
        normal: rim_normal,
        x_axis: rim_x,
        major: rim_major,
        minor: rim_minor,
        start: rim_start,
        span: rim_span,
    }) = body.curve(edge.curve).cloned()
    else {
        return Err(refuse("an elliptical rim expects an ellipse curve"));
    };
    if (rim_span.abs() - TAU).abs() > 1e-6 || edge.vertices[0] != edge.vertices[1] {
        return Err(refuse("a tilted rim blend requires a closed ellipse edge"));
    }
    let old_vertex = edge.vertices[0];
    let faces = index.faces_of_edge(id);
    if faces.len() != 2 {
        return Err(refuse(format!(
            "a solid's edge Edge({}) is bounded by exactly two faces, and this one has {}",
            id.value(),
            faces.len()
        )));
    }
    let mut plane: Option<(&Face, Point3, Vector3)> = None;
    let mut wall: Option<(&Face, Point3, Vector3, f64)> = None;
    for &face in faces {
        let Some(found) = find_face(body, face) else {
            return Err(KernelError::Degenerate {
                what: "the edge names a face this body does not have",
            });
        };
        match body.surface(found.surface) {
            Some(SurfaceDef::Plane { origin, normal }) => plane = Some((found, *origin, *normal)),
            Some(SurfaceDef::Cylinder {
                origin,
                axis,
                radius: stated,
            }) => wall = Some((found, *origin, *axis, *stated)),
            _ => {
                return Err(refuse(
                    "an elliptical rim is blended between a plane and a cylinder, and these faces \
                     are not",
                ));
            }
        }
    }
    let (
        Some((plane_face, plane_origin, plane_normal)),
        Some((wall_face, wall_origin, wall_axis, wall_radius)),
    ) = (plane, wall)
    else {
        return Err(refuse(
            "an elliptical rim is blended between a plane and a cylinder, and these faces are not",
        ));
    };
    let Some(axis) = wall_axis.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the cylinder beside the rim states no axis",
        });
    };
    let Some(plane_normal) = plane_normal.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the plane beside the rim states no normal",
        });
    };
    let cos_tilt = axis.dot(plane_normal);
    if cos_tilt.abs() < 1e-6 {
        return Err(refuse(
            "the plane beside the rim is parallel to the cylinder axis",
        ));
    }
    let plane_outward = match plane_face.sense {
        Sense::Forward => plane_normal,
        Sense::Reversed => plane_normal * -1.0,
    };
    let wall_side = match wall_face.sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    let mut reach = 0.0f64;
    for loop_ in &wall_face.loops {
        for coedge in &loop_.coedges {
            let Some(other) = body.edge(coedge.edge) else {
                continue;
            };
            for vertex in other.vertices {
                if let Some(found) = body.vertex(vertex) {
                    let offset = (found.point - rim_centre).dot(axis);
                    if offset.abs() > reach.abs() {
                        reach = offset;
                    }
                }
            }
        }
    }
    if reach == 0.0 {
        return Err(refuse(
            "the wall beside the rim states no height to stand on",
        ));
    }
    let convex = (axis * reach.signum()).dot(plane_outward) < 0.0;
    let sign = if convex { -1.0 } else { 1.0 };
    let ball_radius = wall_radius + sign * size * wall_side;
    if !(ball_radius.is_finite() && ball_radius > tolerance.linear) {
        return Err(refuse(
            "the radius is wider than the rim it would blend, so no rim is left to trim",
        ));
    }
    if size >= reach.abs() - tolerance.linear {
        return Err(refuse(
            "the radius reaches the far end of the wall it would trim, so the rim has no room for \
             a blend",
        ));
    }
    let (right, up) = CurveDef::basis(axis);
    let old_point =
        body.vertex(old_vertex)
            .map(|found| found.point)
            .ok_or(KernelError::Degenerate {
                what: "the rim names a corner the body does not have",
            })?;
    let radial_seam = old_point - wall_origin;
    let theta_seam = radial_seam.dot(up).atan2(radial_seam.dot(right));
    let denom = axis.dot(plane_outward);
    let base_dot = (plane_origin - wall_origin).dot(plane_outward);
    let w0 = wall_origin + axis * ((base_dot + sign * size) / denom);
    let a_w = right * wall_radius - axis * (ball_radius * right.dot(plane_outward) / denom);
    let b_w = up * wall_radius - axis * (ball_radius * up.dot(plane_outward) / denom);

    let c0 = w0;
    let a_c = right * ball_radius - axis * (ball_radius * right.dot(plane_outward) / denom);
    let b_c = up * ball_radius - axis * (ball_radius * up.dot(plane_outward) / denom);

    let q0 = c0 + plane_outward * (-(sign * size));
    let a_q = a_c;
    let b_q = b_c;

    let eval_trig = |c: Point3, a: Vector3, b: Vector3, th: f64| c + a * th.cos() + b * th.sin();
    if let Some(plane_frame) = frame_of(body, plane_face.id) {
        let slack = tolerance.linear * 32.0;
        for step in 0..16 {
            let th = TAU * step as f64 / 16.0;
            let probe = eval_trig(q0, a_q, b_q, th);
            if !inside_face(body, plane_face.id, plane_frame, probe, slack) {
                return Err(refuse(
                    "the rim's blend would run past the boundary of the plane it lands on, so the \
                     face it leaves is not the shape asked for",
                ));
            }
        }
    }

    let rim_y = rim_normal.cross(rim_x);
    let desired_tangent = (rim_x * (-rim_major * rim_start.sin())
        + rim_y * (rim_minor * rim_start.cos()))
        * rim_span.signum();
    let wall_curve = ellipse_from_trig(w0, a_w, b_w, theta_seam, desired_tangent)
        .ok_or_else(|| refuse("could not parameterize the cylinder trim ellipse"))?;
    let plane_curve = ellipse_from_trig(q0, a_q, b_q, theta_seam, desired_tangent)
        .ok_or_else(|| refuse("could not parameterize the plane trim ellipse"))?;
    let wall_vertex = eval_trig(w0, a_w, b_w, theta_seam);
    let plane_vertex = eval_trig(q0, a_q, b_q, theta_seam);

    // Exact 4-quarter degree-2 rational NURBS in `u` so both `W(theta)` and `Q(theta)` match
    // `CurveDef::Ellipse` to machine precision, and degree-2 (fillet) / degree-1 (chamfer) in `v`.
    let w_quarter = std::f64::consts::FRAC_1_SQRT_2;
    let d_eval_trig =
        |a: Vector3, b: Vector3, th: f64| -> Vector3 { a * (-th.sin()) + b * th.cos() };
    let mid_arc_point = |w_pt: Point3, q_pt: Point3, c_pt: Point3, radius: f64| -> (Point3, f64) {
        let u0 = (w_pt - c_pt).normalized().unwrap_or(right);
        let u1 = (q_pt - c_pt).normalized().unwrap_or(plane_outward);
        let cos_half = ((1.0 + u0.dot(u1)) * 0.5).max(1e-6).sqrt();
        let mid_dir = (u0 + u1).normalized().unwrap_or(u0);
        (c_pt + mid_dir * (radius / cos_half), cos_half)
    };
    let mut control: Vec<Vec<Point3>> = Vec::with_capacity(9);
    let mut weights: Vec<Vec<f64>> = Vec::with_capacity(9);
    for q in 0..4 {
        let th0 = theta_seam + std::f64::consts::FRAC_PI_2 * (q as f64);
        let th_mid = th0 + std::f64::consts::FRAC_PI_4;
        let th1 = th0 + std::f64::consts::FRAC_PI_2;
        let w_0 = eval_trig(w0, a_w, b_w, th0);
        let w_1 = w_0 + d_eval_trig(a_w, b_w, th0);
        let q_0 = eval_trig(q0, a_q, b_q, th0);
        let q_1 = q_0 + d_eval_trig(a_q, b_q, th0);
        match shape {
            Shape::Fillet(radius) => {
                let c_0 = eval_trig(c0, a_c, b_c, th0);
                let (m_0, mw_0) = mid_arc_point(w_0, q_0, c_0, radius);
                let w_2 = eval_trig(w0, a_w, b_w, th1);
                let q_2 = eval_trig(q0, a_q, b_q, th1);
                let c_2 = eval_trig(c0, a_c, b_c, th1);
                let (m_2, mw_2) = mid_arc_point(w_2, q_2, c_2, radius);
                let w_m = eval_trig(w0, a_w, b_w, th_mid);
                let q_m = eval_trig(q0, a_q, b_q, th_mid);
                let c_m = eval_trig(c0, a_c, b_c, th_mid);
                let (m_half, mw_half) = mid_arc_point(w_m, q_m, c_m, radius);
                let mw_1 = (mw_half * w_quarter).max(1e-6);
                let denom_m = 2.0 * mw_1;
                let m_1_vec = (Vector3::from(m_half) * (mw_0 + 2.0 * mw_1 + mw_2)
                    + Vector3::from(m_0) * (-mw_0)
                    + Vector3::from(m_2) * (-mw_2))
                    * (1.0 / denom_m);
                let m_1 = Point3::new(m_1_vec.x, m_1_vec.y, m_1_vec.z);
                control.push(vec![w_0, m_0, q_0]);
                weights.push(vec![1.0, mw_0, 1.0]);
                control.push(vec![w_1, m_1, q_1]);
                weights.push(vec![w_quarter, mw_1, w_quarter]);
            }
            Shape::Chamfer(_)
            | Shape::ChamferAsymmetric { .. }
            | Shape::ChamferDistanceAngle { .. } => {
                control.push(vec![w_0, q_0]);
                weights.push(vec![1.0, 1.0]);
                control.push(vec![w_1, q_1]);
                weights.push(vec![w_quarter, w_quarter]);
            }
        }
    }
    // Closing point at `theta_seam + TAU`.
    let w_end = eval_trig(w0, a_w, b_w, theta_seam);
    let q_end = eval_trig(q0, a_q, b_q, theta_seam);
    match shape {
        Shape::Fillet(radius) => {
            let c_end = eval_trig(c0, a_c, b_c, theta_seam);
            let (m_end, mw_end) = mid_arc_point(w_end, q_end, c_end, radius);
            control.push(vec![w_end, m_end, q_end]);
            weights.push(vec![1.0, mw_end, 1.0]);
        }
        Shape::Chamfer(_)
        | Shape::ChamferAsymmetric { .. }
        | Shape::ChamferDistanceAngle { .. } => {
            control.push(vec![w_end, q_end]);
            weights.push(vec![1.0, 1.0]);
        }
    }
    let knots_u = vec![
        0.0, 0.0, 0.0, 0.25, 0.25, 0.5, 0.5, 0.75, 0.75, 1.0, 1.0, 1.0,
    ];
    let (degree_v, knots_v) = match shape {
        Shape::Fillet(_) => (2usize, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]),
        Shape::Chamfer(_)
        | Shape::ChamferAsymmetric { .. }
        | Shape::ChamferDistanceAngle { .. } => (1usize, vec![0.0, 0.0, 1.0, 1.0]),
    };
    let nurbs = NurbsSurface {
        degree_u: 2,
        degree_v,
        control,
        weights,
        knots_u,
        knots_v,
    };
    let th_mid = theta_seam + std::f64::consts::PI;
    let w_mid = eval_trig(w0, a_w, b_w, th_mid);
    let q_mid = eval_trig(q0, a_q, b_q, th_mid);
    let c_mid = eval_trig(c0, a_c, b_c, th_mid);
    let expected_outward = ((w_mid - c_mid) + (q_mid - c_mid)) * (if convex { 1.0 } else { -1.0 });
    let blend_sense = match crate::nurbs::normal(&nurbs, 0.5, 0.5) {
        Some(n) if n.dot(expected_outward) < 0.0 => Sense::Reversed,
        _ => Sense::Forward,
    };

    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        vertices: body
            .vertices
            .iter()
            .filter(|vertex| vertex.id != old_vertex)
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|found| found.id != id)
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };
    let wall_id = sink.vertex_at(wall_vertex);
    let plane_id = sink.vertex_at(plane_vertex);
    let wall_edge = sink.push_edge(wall_curve, [wall_id, wall_id]);
    let plane_edge = sink.push_edge(plane_curve, [plane_id, plane_id]);

    let mut wall_sense = Sense::Forward;
    let mut plane_sense = Sense::Forward;
    let mut occupants: Vec<Vec<Face>> = vec![Vec::new(); body.shells.len()];
    let mut blend_shell = 0usize;
    for (index, shell) in body.shells.iter().enumerate() {
        let occupants = &mut occupants[index];
        for face in &shell.faces {
            if face.id != wall_face.id && face.id != plane_face.id {
                occupants.push(face.clone());
                continue;
            }
            blend_shell = index;
            let (rim_edge, target) = if face.id == wall_face.id {
                (wall_edge, wall_id)
            } else {
                (plane_edge, plane_id)
            };
            let mut loops = Vec::new();
            for loop_ in &face.loops {
                let mut coedges = Vec::new();
                for coedge in &loop_.coedges {
                    if coedge.edge == id {
                        if face.id == wall_face.id {
                            wall_sense = coedge.sense;
                        } else {
                            plane_sense = coedge.sense;
                        }
                        coedges.push(Coedge {
                            edge: rim_edge,
                            sense: coedge.sense,
                            pcurve: None,
                        });
                        continue;
                    }
                    let Some(other) = body.edge(coedge.edge) else {
                        continue;
                    };
                    if !other.vertices.contains(&old_vertex) {
                        coedges.push(coedge.clone());
                        continue;
                    }
                    let (from, to) = directed(other, coedge.sense);
                    let (edge, sense) = if to == old_vertex {
                        edge_between(&mut sink, from, target)?
                    } else {
                        edge_between(&mut sink, target, to)?
                    };
                    coedges.push(Coedge {
                        edge,
                        sense,
                        pcurve: None,
                    });
                }
                loops.push(Loop {
                    coedges,
                    split: loop_.split,
                    internal: loop_.internal,
                });
            }
            let domain = if face.id == plane_face.id {
                Frame::of(plane_origin, plane_normal)
                    .and_then(|frame| loop_domain(frame, &loops, &sink))
            } else {
                let z0 = (w0 - wall_origin).dot(axis);
                let amp = a_w.dot(axis).hypot(b_w.dot(axis));
                let (w_min, w_max) = (z0 - amp, z0 + amp);
                face.domain.map(|stated| {
                    if reach > 0.0 {
                        Domain::new(stated.u0, stated.u1, w_min, stated.v1.max(w_max))
                    } else {
                        Domain::new(stated.u0, stated.u1, stated.v0.min(w_min), w_max)
                    }
                })
            };
            occupants.push(Face {
                id: face.id,
                surface: face.surface,
                sense: face.sense,
                loops,
                domain,
                tolerance: face.tolerance,
            });
        }
    }
    let surface = sink.push_surface(SurfaceDef::Nurbs(Box::new(nurbs)));
    let band = |edge: EntityId, sense: Sense| Loop {
        coedges: vec![Coedge {
            edge,
            sense,
            pcurve: None,
        }],
        split: None,
        internal: false,
    };
    let blend = Face {
        id: sink.builder.id(),
        surface,
        sense: blend_sense,
        loops: vec![
            band(wall_edge, wall_sense.flipped()),
            band(plane_edge, plane_sense.flipped()),
        ],
        domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
        tolerance,
    };
    if let Some(shell) = occupants.get_mut(blend_shell) {
        shell.push(blend);
    }
    let mut gone: Vec<EntityId> = Vec::new();
    let live: BTreeSet<u64> = occupants
        .iter()
        .flatten()
        .flat_map(|face| face.loops.iter())
        .flat_map(|loop_| loop_.coedges.iter())
        .map(|coedge| coedge.edge.value())
        .collect();
    sink.edges.retain(|edge| {
        if live.contains(&edge.id.value()) {
            true
        } else {
            gone.push(edge.id);
            false
        }
    });
    let mut journal = sink.builder.take_journal().unwrap_or_default();
    journal.deleted(id);
    journal.deleted(old_vertex);
    for edge in gone {
        journal.deleted(edge);
    }
    let body_id = sink.builder.id();
    let mut out = Body {
        id: body_id,
        kind: BodyKind::Solid,
        sweep: None,
        shells: occupants.into_iter().map(|faces| Shell { faces }).collect(),
        edges: sink.edges,
        vertices: sink.vertices,
        surfaces: sink.surfaces,
        curves: sink.curves,
        tolerance,
    };
    wind_outward(&mut out);
    crate::pcurve::fill_pcurves(&mut out);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(BlendResult { body: out, journal })
}

/// A straight edge between two vertices, minted once so both coedges of a seam share it.
fn edge_between(
    sink: &mut Sink,
    a: EntityId,
    b: EntityId,
) -> Result<(EntityId, Sense), KernelError> {
    let (low, high, sense) = if a.value() <= b.value() {
        (a, b, Sense::Forward)
    } else {
        (b, a, Sense::Reversed)
    };
    if let Some(found) = sink
        .edges
        .iter()
        .find(|edge| edge.vertices == [low, high])
        .map(|edge| edge.id)
    {
        return Ok((found, sense));
    }
    let (Some(from), Some(to)) = (sink.point_of(low), sink.point_of(high)) else {
        return Err(KernelError::Degenerate {
            what: "a trim moved a seam to a corner the body does not have",
        });
    };
    Ok((sink.push_edge(line_between(from, to), [low, high]), sense))
}

// ---------------------------------------------------------------------------------------------
// Curved-curved / oblique rolling-ball NURBS ribbon + `parting` trim.
// ---------------------------------------------------------------------------------------------

fn outward_normal_at(surface: &SurfaceDef, sense: Sense, u: f64, v: f64) -> Option<Vector3> {
    use crate::surface_eval::SurfaceEval;
    let n = surface.eval(u, v).normal.normalized()?;
    Some(match sense {
        Sense::Forward => n,
        Sense::Reversed => n * -1.0,
    })
}

fn point_inside_face_uv(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    pt: Point3,
    step: f64,
    tolerance: Tolerance,
) -> bool {
    use crate::surface_eval::SurfaceEval;
    let Some(proj) = surface.closest_point(pt, None, tolerance.linear) else {
        return false;
    };
    let delta = proj.point - pt;
    let tan_err = if let Some(n) = surface.eval(proj.u, proj.v).normal.normalized() {
        (delta - n * delta.dot(n)).length()
    } else {
        delta.length()
    };
    if tan_err > step * 0.25 {
        return false;
    }
    crate::classify::point_in_face_uv(body, face, (proj.u, proj.v), tolerance)
}

/// Compute normal curvature `kappa_n` of `surface` (oriented by `sense`) at `point` along unit `tangent`.
fn normal_curvature_along(
    surface: &SurfaceDef,
    sense: Sense,
    point: Point3,
    tangent: Vector3,
    normal: Vector3,
    tol: f64,
) -> f64 {
    use crate::surface_eval::SurfaceEval;
    if matches!(surface, SurfaceDef::Plane { .. }) {
        return 0.0;
    }
    if let SurfaceDef::Nurbs(nurbs) = surface
        && let Some(pr) = surface.closest_point(point, None, tol)
    {
        let d2 = crate::nurbs_ops::evaluate_surface_d2(nurbs, pr.u, pr.v);
        let e = d2.du.dot(d2.du);
        let f = d2.du.dot(d2.dv);
        let g = d2.dv.dot(d2.dv);
        let det = e * g - f * f;
        if det.abs() > 1e-18 {
            let ru = tangent.dot(d2.du);
            let rv = tangent.dot(d2.dv);
            let wu = (ru * g - rv * f) / det;
            let wv = (e * rv - f * ru) / det;
            let s_dd = d2.duu * (wu * wu) + d2.duv * (2.0 * wu * wv) + d2.dvv * (wv * wv);
            return s_dd.dot(normal);
        }
    }
    let eps = (tol * 100.0).clamp(1e-5, 1e-3);
    let n_at = |pt: Point3| -> Option<Vector3> {
        let pr = surface.closest_point(pt, None, tol)?;
        outward_normal_at(surface, sense, pr.u, pr.v)
    };
    if let (Some(n_p), Some(n_m)) = (n_at(point + tangent * eps), n_at(point + tangent * (-eps))) {
        let dn_ds = (n_p - n_m) * (0.5 / eps);
        return -dn_ds.dot(tangent);
    }
    0.0
}

/// Build a degree-3 (`u`) by degree-5 (`v`) curvature-continuous (`G2`) NURBS ribbon surface
/// matching both support normals and normal curvatures along `ctrl_a` and `ctrl_b`.
#[allow(clippy::too_many_arguments)]
fn build_g2_ribbon_nurbs(
    surf_a: &SurfaceDef,
    sense_a: Sense,
    surf_b: &SurfaceDef,
    sense_b: Sense,
    ctrl_a: &[Point3],
    ctrl_b: &[Point3],
    ctrl_c: &[Point3],
    n_a_mid: Vector3,
    n_b_mid: Vector3,
    knots_u: Vec<f64>,
    tolerance: Tolerance,
) -> Result<(NurbsSurface, Vec<[Point3; 6]>), KernelError> {
    use crate::surface_eval::SurfaceEval;
    let n_u = ctrl_a.len();
    let mut control = Vec::with_capacity(n_u);
    let mut weights = Vec::with_capacity(n_u);
    let mut sections = Vec::with_capacity(n_u);
    for i in 0..n_u {
        let p0 = ctrl_a[i];
        let p5 = ctrl_b[i];
        let n_a = surf_a
            .closest_point(p0, None, tolerance.linear)
            .and_then(|pr| outward_normal_at(surf_a, sense_a, pr.u, pr.v))
            .unwrap_or(n_a_mid);
        let n_b = surf_b
            .closest_point(p5, None, tolerance.linear)
            .and_then(|pr| outward_normal_at(surf_b, sense_b, pr.u, pr.v))
            .unwrap_or(n_b_mid);
        let chord = p5 - p0;
        let chord_len = chord.length().max(tolerance.linear);
        let t_a = (chord - n_a * chord.dot(n_a))
            .normalized()
            .or_else(|| (ctrl_c[i] - p0).normalized())
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        let t_b = (chord - n_b * chord.dot(n_b))
            .normalized()
            .or_else(|| (p5 - ctrl_c[i]).normalized())
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        let d_a = chord.dot(t_a).abs().max(chord_len * 0.25);
        let d_b = chord.dot(t_b).abs().max(chord_len * 0.25);
        let l_a = 1.4 * d_a;
        let l_b = 1.4 * d_b;
        let p1 = p0 + t_a * (l_a / 5.0);
        let p4 = p5 + t_b * (-l_b / 5.0);
        let kappa_a = normal_curvature_along(surf_a, sense_a, p0, t_a, n_a, tolerance.linear);
        let kappa_b = normal_curvature_along(surf_b, sense_b, p5, t_b, n_b, tolerance.linear);
        let off_a = (kappa_a * l_a * l_a / 20.0).clamp(-0.4 * chord_len, 0.4 * chord_len);
        let off_b = (kappa_b * l_b * l_b / 20.0).clamp(-0.4 * chord_len, 0.4 * chord_len);
        let p2 = p1 + (p1 - p0) + n_a * off_a;
        let p3 = p4 + (p4 - p5) + n_b * off_b;
        let sec = [p0, p1, p2, p3, p4, p5];
        sections.push(sec);
        control.push(sec.to_vec());
        weights.push(vec![1.0; 6]);
    }
    let knots_v = vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let ribbon_nurbs =
        NurbsSurface::new(3, 5, control, weights, knots_u, knots_v).map_err(|_| {
            KernelError::Degenerate {
                what: "G2 rolling-ball NURBS ribbon surface construction failed",
            }
        })?;
    Ok((ribbon_nurbs, sections))
}

/// Build a cross-section curve from either a circular quadratic section or a G2 degree-5 section.
fn make_cross_section_curve(
    pa: Point3,
    pb: Point3,
    mid: Point3,
    w: f64,
    g2_sec: Option<&[Point3; 6]>,
) -> Result<CurveDef, KernelError> {
    if let Some(sec) = g2_sec {
        let mut pts = sec.to_vec();
        pts[0] = pa;
        pts[5] = pb;
        return Ok(CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(
                5,
                pts,
                vec![1.0; 6],
                vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            )
            .map_err(|_| KernelError::Degenerate {
                what: "failed to construct G2 cross-section curve",
            })?,
        ));
    }
    Ok(CurveDef::Nurbs(
        cadio_model::NurbsCurve::new(
            2,
            vec![pa, mid, pb],
            vec![1.0, w, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to construct circular cross-section curve",
        })?,
    ))
}

/// Flip a `PCurve` when its edge sense is reversed during sewing.
fn flip_pcurve(p: &cadio_model::PCurve) -> cadio_model::PCurve {
    match p {
        cadio_model::PCurve::Line2 { from, to } => cadio_model::PCurve::Line2 {
            from: *to,
            to: *from,
        },
        cadio_model::PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => cadio_model::PCurve::Circle2 {
            centre: *centre,
            radius: *radius,
            start: *start + *span,
            span: -*span,
        },
        cadio_model::PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => cadio_model::PCurve::Ellipse2 {
            centre: *centre,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: *start + *span,
            span: -*span,
        },
        cadio_model::PCurve::Nurbs2(n) => {
            let mut ctrl = n.control.clone();
            ctrl.reverse();
            let mut wts = n.weights.clone();
            wts.reverse();
            let u0 = *n.knots.first().unwrap_or(&0.0);
            let u1 = *n.knots.last().unwrap_or(&1.0);
            let knots: Vec<f64> = n.knots.iter().rev().map(|&k| u0 + u1 - k).collect();
            cadio_model::NurbsCurve2::new(n.degree, ctrl, wts, knots)
                .map(cadio_model::PCurve::Nurbs2)
                .unwrap_or_else(|_| p.clone())
        }
    }
}

/// Ensure every coedge on `face` has a synchronized `PCurve` verified by `pcurve::agrees`.
fn ensure_face_pcurves(sink: &Sink, face: &mut Face, tolerance: Tolerance) {
    let Some(surf) = sink.surfaces.get(face.surface.0) else {
        return;
    };
    let dom = face.domain;
    for l in &mut face.loops {
        for c in &mut l.coedges {
            let Some(e) = sink.edges.iter().find(|e| e.id == c.edge) else {
                continue;
            };
            let Some(cv) = sink.curves.get(e.curve.0) else {
                continue;
            };
            let needs_proj = match &c.pcurve {
                None => true,
                Some(pc) => !crate::pcurve::agrees(surf, cv, pc, tolerance.linear * 16.0),
            };
            if needs_proj
                && let Some(pc) =
                    parting::PartingContext::project_curve_pcurve(surf, dom, cv, tolerance)
                && crate::pcurve::agrees(surf, cv, &pc, tolerance.linear * 64.0)
            {
                c.pcurve = Some(pc);
            }
        }
    }
}

/// If every control point of `ns` lies within `tol` of a single plane, return `(origin, normal)`
/// oriented to match the surface evaluation normal at `(u_mid, v_mid)`.
fn planar_nurbs_plane(ns: &NurbsSurface, tol: f64) -> Option<(Point3, Vector3)> {
    use crate::surface_eval::SurfaceEval;
    let ([u0, u1], [v0, v1]) = ns.domain();
    let u_mid = 0.5 * (u0 + u1);
    let v_mid = 0.5 * (v0 + v1);
    let ns_sdef = SurfaceDef::Nurbs(Box::new(ns.clone()));
    let mut sample_pts: Vec<Point3> = Vec::with_capacity(12);
    for iu in 0..4 {
        let u = u0 + (u1 - u0) * (iu as f64 / 4.0);
        for &v in &[v0, v_mid, v1] {
            sample_pts.push(ns_sdef.eval(u, v).point);
        }
    }
    let mut best_plane: Option<(f64, Point3, Vector3)> = None;
    for i in 0..sample_pts.len() {
        for j in (i + 1)..sample_pts.len() {
            for k in (j + 1)..sample_pts.len() {
                let cross = (sample_pts[j] - sample_pts[i]).cross(sample_pts[k] - sample_pts[i]);
                let area = cross.length();
                if area > 1e-12
                    && best_plane.is_none_or(|(ba, _, _)| area > ba)
                    && let Some(n) = cross.normalized()
                {
                    best_plane = Some((area, sample_pts[i], n));
                }
            }
        }
    }
    let (_, p0, mut plane_n) = best_plane?;
    let max_dev = ns
        .control
        .iter()
        .flatten()
        .map(|&cp| (cp - p0).dot(plane_n).abs())
        .fold(0.0_f64, f64::max);
    if max_dev > tol {
        return None;
    }
    let n_eval = ns_sdef.eval(u_mid, v_mid).normal;
    if plane_n.dot(n_eval) < 0.0 {
        plane_n = plane_n * -1.0;
    }
    Some((p0, plane_n))
}

/// Remove periodic/polar seams from a trimmed `SurfaceDef::Nurbs` face so `tessellate` meshes
/// non-seam patches cleanly: converts flat planar caps (such as polar loft caps) to `Plane`
/// without the degenerate seam edge, and splits single-seam non-planar NURBS walls at `u_mid`.
fn unseam_nurbs_face(sink: &mut Sink, face: &mut Face, tolerance: Tolerance) -> Vec<Face> {
    use crate::surface_eval::SurfaceEval;

    if face.loops.len() != 1 {
        return Vec::new();
    }
    let Some(SurfaceDef::Nurbs(ns_box)) = sink.surfaces.get(face.surface.0) else {
        return Vec::new();
    };
    let ns_sdef = SurfaceDef::Nurbs(ns_box.clone());
    let ns = (**ns_box).clone();
    let mut dir_seen: BTreeMap<u64, (bool, bool)> = BTreeMap::new();
    for c in &face.loops[0].coedges {
        let entry = dir_seen.entry(c.edge.value()).or_insert((false, false));
        match c.sense {
            Sense::Forward => entry.0 = true,
            Sense::Reversed => entry.1 = true,
        }
    }
    let seam_ids: BTreeSet<u64> = dir_seen
        .into_iter()
        .filter_map(|(id, (f, r))| (f && r).then_some(id))
        .collect();
    let has_polar_edge = {
        let nu = ns.control.len();
        let nv = ns.control.first().map_or(0, Vec::len);
        let collapse_row = |r: &[Point3]| {
            r.first()
                .is_some_and(|p0| r.iter().all(|p| p.distance(*p0) <= tolerance.linear * 16.0))
        };
        let collapse_col = |j: usize| {
            ns.control.first().map(|r| r[j]).is_some_and(|p0| {
                ns.control
                    .iter()
                    .all(|r| r[j].distance(p0) <= tolerance.linear * 16.0)
            })
        };
        (nu > 1 && (collapse_row(&ns.control[0]) || collapse_row(&ns.control[nu - 1])))
            || (nv > 1 && (collapse_col(0) || collapse_col(nv - 1)))
    };
    if seam_ids.is_empty() && !has_polar_edge {
        return Vec::new();
    }

    let ([u0, u1], [v0, v1]) = ns.domain();
    let u_mid = 0.5 * (u0 + u1);

    // 1. Planar NURBS face with polar/periodic seam -> exact Plane with seam stripped.
    if let Some((p0, plane_n)) = planar_nurbs_plane(&ns, tolerance.linear * 16.0) {
        let cleaned: Vec<Coedge> = face.loops[0]
            .coedges
            .iter()
            .filter(|c| !seam_ids.contains(&c.edge.value()))
            .cloned()
            .map(|mut c| {
                c.pcurve = None;
                c
            })
            .collect();
        if cleaned.len() >= 3 {
            let closed_ok = (0..cleaned.len()).all(|idx| {
                let a = &cleaned[idx];
                let b = &cleaned[(idx + 1) % cleaned.len()];
                let end_v = sink.edges.iter().find(|e| e.id == a.edge).map(|e| {
                    if a.sense == Sense::Forward {
                        e.vertices[1]
                    } else {
                        e.vertices[0]
                    }
                });
                let start_v = sink.edges.iter().find(|e| e.id == b.edge).map(|e| {
                    if b.sense == Sense::Forward {
                        e.vertices[0]
                    } else {
                        e.vertices[1]
                    }
                });
                end_v.is_some() && end_v == start_v
            });
            if closed_ok {
                face.surface = sink.push_surface(SurfaceDef::plane(p0, plane_n));
                face.domain = None;
                face.loops[0].coedges = cleaned;
                ensure_face_pcurves(sink, face, tolerance);
                return Vec::new();
            }
        }
    }

    // 2. Non-planar single-seam NURBS face -> split across `u_mid` between existing vertices.
    if seam_ids.len() != 1 {
        return Vec::new();
    }
    let seam_id = *seam_ids.iter().next().expect("nonempty");
    let coedges = &face.loops[0].coedges;
    let seam_positions: Vec<usize> = coedges
        .iter()
        .enumerate()
        .filter_map(|(i, c)| (c.edge.value() == seam_id).then_some(i))
        .collect();
    if seam_positions.len() != 2 {
        return Vec::new();
    }
    let (pos0, pos1) = (seam_positions[0], seam_positions[1]);
    let mut chain_a: Vec<Coedge> = Vec::new();
    let mut i = (pos0 + 1) % coedges.len();
    while i != pos1 {
        chain_a.push(coedges[i].clone());
        i = (i + 1) % coedges.len();
    }
    let mut chain_b: Vec<Coedge> = Vec::new();
    i = (pos1 + 1) % coedges.len();
    while i != pos0 {
        chain_b.push(coedges[i].clone());
        i = (i + 1) % coedges.len();
    }
    let split_candidates = |chain: &[Coedge]| -> Vec<(usize, EntityId, f64, f64)> {
        let mut out = Vec::new();
        for split_idx in 1..chain.len() {
            let c = &chain[split_idx - 1];
            let Some(e) = sink.edges.iter().find(|e| e.id == c.edge) else {
                continue;
            };
            let vid = if c.sense == Sense::Forward {
                e.vertices[1]
            } else {
                e.vertices[0]
            };
            let Some(pt) = sink.point_of(vid) else {
                continue;
            };
            if let Some(pr) = ns_sdef.closest_point(pt, None, tolerance.linear) {
                out.push((split_idx, vid, pr.u, pr.v));
            }
        }
        out
    };
    let cands_a = split_candidates(&chain_a);
    let cands_b = split_candidates(&chain_b);
    let mut best_pair: Option<(f64, usize, EntityId, f64, usize, EntityId, f64)> = None;
    for &(ia, va, ua, vva) in &cands_a {
        for &(ib, vb, ub, vvb) in &cands_b {
            if va == vb || (vva - vvb).abs() < 0.5 * (v1 - v0) {
                continue;
            }
            let err = (ua - u_mid).abs() + (ub - u_mid).abs();
            if err <= 1e-2 && best_pair.is_none_or(|(be, ..)| err < be) {
                best_pair = Some((err, ia, va, vva, ib, vb, vvb));
            }
        }
    }
    let Some((_, ia, va, vva, ib, vb, vvb)) = best_pair else {
        return Vec::new();
    };
    let Ok((ns_low, ns_high)) = crate::nurbs_ops::split_surface_u(&ns, u_mid) else {
        return Vec::new();
    };
    let (Some(pa), Some(pb)) = (sink.point_of(va), sink.point_of(vb)) else {
        return Vec::new();
    };
    let straight_cv = CurveDef::line(pa, pb);
    let max_line_dev = (1..16)
        .map(|s| {
            let t = s as f64 / 16.0;
            let p_surf = ns_sdef.eval(u_mid, vva + (vvb - vva) * t).point;
            p_surf.distance(straight_cv.point_at(t))
        })
        .fold(0.0_f64, f64::max);
    let split_cv = if max_line_dev <= tolerance.linear * 0.5 {
        straight_cv
    } else if let Ok(mut ctrl) =
        fit_uniform_cubic(|t| ns_sdef.eval(u_mid, vva + (vvb - vva) * t).point, 8)
    {
        let n_c = ctrl.len();
        ctrl[0] = pa;
        ctrl[n_c - 1] = pb;
        CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(3, ctrl, vec![1.0; n_c], uniform_cubic_knots(8))
                .unwrap_or_else(|_| unreachable!()),
        )
    } else {
        straight_cv
    };
    let split_e = sink.push_edge(split_cv, [va, vb]);

    let (a_pre, a_post) = chain_a.split_at(ia);
    let (b_pre, b_post) = chain_b.split_at(ib);

    let mut loop_1: Vec<Coedge> = Vec::with_capacity(a_pre.len() + b_post.len() + 2);
    loop_1.extend(a_pre.iter().cloned());
    loop_1.push(Coedge {
        edge: split_e,
        sense: Sense::Forward,
        pcurve: None,
    });
    loop_1.extend(b_post.iter().cloned());
    loop_1.push(coedges[pos0].clone());
    for c in &mut loop_1 {
        c.pcurve = None;
    }

    let mut loop_2: Vec<Coedge> = Vec::with_capacity(a_post.len() + b_pre.len() + 2);
    loop_2.extend(a_post.iter().cloned());
    loop_2.push(coedges[pos1].clone());
    loop_2.extend(b_pre.iter().cloned());
    loop_2.push(Coedge {
        edge: split_e,
        sense: Sense::Reversed,
        pcurve: None,
    });
    for c in &mut loop_2 {
        c.pcurve = None;
    }

    let avg_u = |loop_cs: &[Coedge]| -> f64 {
        let mut sum = 0.0;
        let mut cnt = 0usize;
        for c in loop_cs {
            if c.edge.value() == seam_id || c.edge == split_e {
                continue;
            }
            if let Some(e) = sink.edges.iter().find(|e| e.id == c.edge)
                && let Some(cv) = sink.curves.get(e.curve.0)
                && let Some(pr) = ns_sdef.closest_point(cv.point_at(0.5), None, tolerance.linear)
            {
                sum += pr.u;
                cnt += 1;
            }
        }
        if cnt > 0 { sum / cnt as f64 } else { u_mid }
    };
    let (low_loop, high_loop) = if avg_u(&loop_1) <= avg_u(&loop_2) {
        (loop_1, loop_2)
    } else {
        (loop_2, loop_1)
    };

    let (lu, lv) = ns_low.domain();
    let (hu, hv) = ns_high.domain();
    face.surface = sink.push_surface(SurfaceDef::Nurbs(Box::new(ns_low)));
    face.domain = Some(Domain::new(lu[0], lu[1], lv[0], lv[1]));
    face.loops[0].coedges = low_loop;
    ensure_face_pcurves(sink, face, tolerance);

    let mut other_face = Face {
        id: sink.builder.id(),
        surface: sink.push_surface(SurfaceDef::Nurbs(Box::new(ns_high))),
        sense: face.sense,
        loops: vec![Loop {
            coedges: high_loop,
            split: None,
            internal: false,
        }],
        domain: Some(Domain::new(hu[0], hu[1], hv[0], hv[1])),
        tolerance: face.tolerance,
    };
    ensure_face_pcurves(sink, &mut other_face, tolerance);
    vec![other_face]
}

/// Rolling-ball NURBS ribbon blend along a curved or curved-face edge, trimmed via `parting`.
fn rolling_ball_nurbs_blend(
    body: &Body,
    edge_id: EntityId,
    radius: f64,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    rolling_ball_nurbs_blend_law(body, edge_id, &RadiusLaw::Constant(radius), None, tolerance)
}

/// Variable-radius or chordal-width rolling-ball NURBS ribbon blend along an arbitrary `CurveDef`
/// (`Line`, `Arc`, `Circle`, `Nurbs`), supporting both closed loops and open edges.
fn rolling_ball_nurbs_blend_law(
    body: &Body,
    edge_id: EntityId,
    law: &RadiusLaw,
    chord_width: Option<f64>,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    rolling_ball_nurbs_blend_law_with_continuity(
        body,
        edge_id,
        law,
        chord_width,
        BlendContinuity::G1Circular,
        tolerance,
    )
}

/// Extract the active C^0-bounded smooth NURBS panel containing `uv_in`, returning both the
/// smoothly extrapolated evaluation surface and the un-extrapolated active panel domain (when split).
fn eval_surface_for_edge(surf: &SurfaceDef, uv_in: (f64, f64)) -> (SurfaceDef, Option<Domain>) {
    use crate::surface_eval::SurfaceEval;
    let SurfaceDef::Nurbs(orig) = surf else {
        return (surf.clone(), None);
    };
    if let Some((p0, n)) = planar_nurbs_plane(orig, 1e-5) {
        return (SurfaceDef::plane(p0, n), None);
    }
    let mut panel = (**orig).clone();
    let ([u_min, u_max], [v_min, v_max]) = panel.domain();
    let collect_c0_splits = |knots: &[f64], deg: usize, lo: f64, hi: f64| -> Vec<f64> {
        let mut splits = Vec::new();
        let mut idx = 0;
        while idx < knots.len() {
            let k = knots[idx];
            let mut end = idx + 1;
            while end < knots.len() && (knots[end] - k).abs() <= 1e-12 {
                end += 1;
            }
            let mult = end - idx;
            if mult >= deg && k > lo + 1e-9 && k < hi - 1e-9 {
                splits.push(k);
            }
            idx = end;
        }
        splits
    };

    let c0_u = collect_c0_splits(&panel.knots_u, panel.degree_u, u_min, u_max);
    let split_u_hi = c0_u.iter().copied().find(|&k| k > uv_in.0 + 1e-9);
    let split_u_lo = c0_u.iter().copied().rfind(|&k| k < uv_in.0 - 1e-9);
    let did_split_u = split_u_hi.is_some() || split_u_lo.is_some();
    if let Some(u_hi) = split_u_hi
        && let Ok((left, _)) = crate::nurbs_ops::split_surface_u(&panel, u_hi)
    {
        panel = left;
    }
    if let Some(u_lo) = split_u_lo
        && let Ok((_, right)) = crate::nurbs_ops::split_surface_u(&panel, u_lo)
    {
        panel = right;
    }

    let c0_v = collect_c0_splits(&panel.knots_v, panel.degree_v, v_min, v_max);
    let split_v_hi = c0_v.iter().copied().find(|&k| k > uv_in.1 + 1e-9);
    let split_v_lo = c0_v.iter().copied().rfind(|&k| k < uv_in.1 - 1e-9);
    let did_split_v = split_v_hi.is_some() || split_v_lo.is_some();
    if let Some(v_hi) = split_v_hi
        && let Ok((bot, _)) = crate::nurbs_ops::split_surface_v(&panel, v_hi)
    {
        panel = bot;
    }
    if let Some(v_lo) = split_v_lo
        && let Ok((_, top)) = crate::nurbs_ops::split_surface_v(&panel, v_lo)
    {
        panel = top;
    }

    let (pu, pv) = surf.period();
    let ([pu0, pu1], [pv0, pv1]) = panel.domain();
    let panel_dom = (did_split_u || did_split_v).then(|| Domain::new(pu0, pu1, pv0, pv1));
    let panel_surf = SurfaceDef::Nurbs(Box::new(panel.clone()));
    let closed_u_unsplit = !did_split_u
        && panel_surf
            .eval(pu0, 0.5 * (pv0 + pv1))
            .point
            .distance(panel_surf.eval(pu1, 0.5 * (pv0 + pv1)).point)
            <= 1e-6;
    let closed_v_unsplit = !did_split_v
        && panel_surf
            .eval(0.5 * (pu0 + pu1), pv0)
            .point
            .distance(panel_surf.eval(0.5 * (pu0 + pu1), pv1).point)
            <= 1e-6;
    let du = (pu1 - pu0).abs() * 0.05;
    let dv = (pv1 - pv0).abs() * 0.05;
    let edge_nondegenerate = |u_side: bool, at_low: bool| -> bool {
        if u_side {
            let u = if at_low { pu0 } else { pu1 };
            panel_surf
                .eval(u, pv0)
                .point
                .distance(panel_surf.eval(u, pv1).point)
                > 1e-6
        } else {
            let v = if at_low { pv0 } else { pv1 };
            panel_surf
                .eval(pu0, v)
                .point
                .distance(panel_surf.eval(pu1, v).point)
                > 1e-6
        }
    };
    if (did_split_u || (pu.is_none() && !closed_u_unsplit)) && du > 1e-9 {
        if edge_nondegenerate(true, true)
            && let Ok(ext) = crate::nurbs_ops::extrapolate_surface(
                &panel,
                crate::nurbs_ops::SurfaceSide::LowU,
                du,
            )
        {
            panel = ext;
        }
        if edge_nondegenerate(true, false)
            && let Ok(ext) = crate::nurbs_ops::extrapolate_surface(
                &panel,
                crate::nurbs_ops::SurfaceSide::HighU,
                du,
            )
        {
            panel = ext;
        }
    }
    if (did_split_v || (pv.is_none() && !closed_v_unsplit)) && dv > 1e-9 {
        if edge_nondegenerate(false, true)
            && let Ok(ext) = crate::nurbs_ops::extrapolate_surface(
                &panel,
                crate::nurbs_ops::SurfaceSide::LowV,
                dv,
            )
        {
            panel = ext;
        }
        if edge_nondegenerate(false, false)
            && let Ok(ext) = crate::nurbs_ops::extrapolate_surface(
                &panel,
                crate::nurbs_ops::SurfaceSide::HighV,
                dv,
            )
        {
            panel = ext;
        }
    }
    (SurfaceDef::Nurbs(Box::new(panel)), panel_dom)
}

/// Build a surface-lying setback split leg connecting boundary point `p_vk` to interior rail
/// endpoint `q_k` on `face`, snapping its pcurve endpoints cleanly to `(uv_vk, uv_qk)`.
fn build_setback_leg_split(
    surf: &SurfaceDef,
    dom: Option<Domain>,
    p_vk: Point3,
    q_k: Point3,
    uv_vk: Point2,
    uv_qk: Point2,
    tolerance: Tolerance,
) -> Result<crate::face_split::SplitCurve, KernelError> {
    use crate::surface_eval::SurfaceEval;

    let curve_3d = if matches!(surf, SurfaceDef::Plane { .. }) {
        line_between(p_vk, q_k)
    } else {
        let samples = 16usize;
        let pts: Vec<Point3> = (0..=samples)
            .map(|i| {
                if i == 0 {
                    p_vk
                } else if i == samples {
                    q_k
                } else {
                    let s = i as f64 / samples as f64;
                    let raw = Point3::new(
                        p_vk.x + (q_k.x - p_vk.x) * s,
                        p_vk.y + (q_k.y - p_vk.y) * s,
                        p_vk.z + (q_k.z - p_vk.z) * s,
                    );
                    surf.closest_point(raw, dom, tolerance.linear)
                        .map_or(raw, |pr| pr.point)
                }
            })
            .collect();
        let eval_pts = |u: f64| -> Point3 {
            let scaled = (u.clamp(0.0, 1.0) * samples as f64).min(samples as f64);
            let idx = (scaled.floor() as usize).min(samples - 1);
            let frac = scaled - idx as f64;
            Point3::new(
                pts[idx].x + (pts[idx + 1].x - pts[idx].x) * frac,
                pts[idx].y + (pts[idx + 1].y - pts[idx].y) * frac,
                pts[idx].z + (pts[idx + 1].z - pts[idx].z) * frac,
            )
        };
        let mut fit_spans = 1usize;
        let mut ctrl = fit_uniform_cubic(eval_pts, fit_spans)?;
        ctrl[0] = p_vk;
        *ctrl.last_mut().expect("nonempty") = q_k;
        let mut nurbs = cadio_model::NurbsCurve::new(
            3,
            ctrl,
            vec![1.0; fit_spans + 3],
            uniform_cubic_knots(fit_spans),
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to construct setback leg NURBS curve",
        })?;
        let mut max_err = 0.0_f64;
        for i in 1..samples {
            let p = nurbs.point_at(i as f64 / samples as f64);
            let d = surf
                .closest_point(p, dom, tolerance.linear)
                .map_or(0.0, |pr| pr.point.distance(p));
            max_err = max_err.max(d);
        }
        if max_err > tolerance.linear * 0.5 {
            fit_spans = 4;
            let mut ctrl4 = fit_uniform_cubic(eval_pts, fit_spans)?;
            ctrl4[0] = p_vk;
            *ctrl4.last_mut().expect("nonempty") = q_k;
            nurbs = cadio_model::NurbsCurve::new(
                3,
                ctrl4,
                vec![1.0; fit_spans + 3],
                uniform_cubic_knots(fit_spans),
            )
            .map_err(|_| KernelError::Degenerate {
                what: "failed to refine setback leg NURBS curve",
            })?;
        }
        CurveDef::Nurbs(nurbs)
    };
    let mut pc = parting::PartingContext::project_curve_pcurve(surf, dom, &curve_3d, tolerance)
        .ok_or_else(|| refuse("failed to project setback leg onto face surface"))?;
    if let cadio_model::PCurve::Line2 { from, to } = &mut pc {
        *from = uv_vk;
        *to = uv_qk;
    } else if let cadio_model::PCurve::Nurbs2(spline) = &mut pc
        && spline.control.len() >= 2
    {
        if spline.control[0].distance(uv_vk) <= tolerance.linear * 64.0 + 1e-4 {
            spline.control[0] = uv_vk;
        }
        let last = spline.control.len() - 1;
        if spline.control[last].distance(uv_qk) <= tolerance.linear * 64.0 + 1e-4 {
            spline.control[last] = uv_qk;
        }
    }
    Ok(crate::face_split::SplitCurve::new(curve_3d, pc, false))
}

/// Construct a planar or non-degenerate rational cubic Bézier triangle surface closing a 3-edge
/// setback cap around `(v_k, va_k, vb_k)`, oriented opposite to `ribbon` along `end_arc`.
#[allow(clippy::too_many_arguments)]
fn build_triangular_setback_cap_face(
    sink: &mut Sink,
    p_vk: Point3,
    pa_k: Point3,
    pb_k: Point3,
    leg_a: (&CurveDef, Coedge, bool),
    end_arc: (&CurveDef, Coedge),
    leg_b: (&CurveDef, Coedge, bool),
) -> Result<Face, KernelError> {
    let flip_cap = end_arc.1.sense == Sense::Reversed;
    let cap_n = if !flip_cap {
        (pa_k - p_vk).cross(pb_k - p_vk)
    } else {
        (pb_k - p_vk).cross(pa_k - p_vk)
    }
    .normalized()
    .ok_or(KernelError::Degenerate {
        what: "triangular setback cap vertices are collinear",
    })?;
    let mut max_plane_dev = 0.0_f64;
    for curve in [leg_a.0, end_arc.0, leg_b.0] {
        for s in [0.25, 0.5, 0.75] {
            let dev = ((curve.point_at(s) - p_vk).dot(cap_n)).abs();
            max_plane_dev = max_plane_dev.max(dev);
        }
    }
    let mut coedges = if !flip_cap {
        vec![leg_a.1, end_arc.1, leg_b.1]
    } else {
        let mut lb = leg_b.1;
        lb.sense = lb.sense.flipped();
        let mut la = leg_a.1;
        la.sense = la.sense.flipped();
        vec![lb, end_arc.1, la]
    };
    if max_plane_dev <= sink.tolerance.linear * 0.5 {
        let frame = Frame::of(p_vk, cap_n).ok_or(KernelError::Degenerate {
            what: "triangular setback cap has degenerate frame",
        })?;
        for c in &mut coedges {
            c.pcurve = None;
        }
        let loop_ = Loop {
            coedges,
            split: None,
            internal: false,
        };
        let domain = loop_domain(frame, std::slice::from_ref(&loop_), sink);
        let surface = sink.push_surface(SurfaceDef::plane(p_vk, cap_n));
        let id = sink.builder.id();
        return Ok(Face {
            id,
            surface,
            sense: Sense::Forward,
            loops: vec![loop_],
            domain,
            tolerance: sink.tolerance,
        });
    }

    let to_cubic_h = |curve: &CurveDef, forward: bool| -> [[f64; 4]; 4] {
        let eval_h = |u: f64| -> [f64; 4] {
            let p = curve.point_at(if forward { u } else { 1.0 - u });
            [p.x, p.y, p.z, 1.0]
        };
        if let CurveDef::Nurbs(n) = curve {
            if n.degree == 2 && n.control.len() == 3 {
                let h = |i: usize| -> [f64; 4] {
                    let w = n.weights.get(i).copied().unwrap_or(1.0);
                    let p = n.control[i];
                    [p.x * w, p.y * w, p.z * w, w]
                };
                let (h0, h1, h2) = if forward {
                    (h(0), h(1), h(2))
                } else {
                    (h(2), h(1), h(0))
                };
                let mut c1 = [0.0; 4];
                let mut c2 = [0.0; 4];
                for d in 0..4 {
                    c1[d] = (h0[d] + 2.0 * h1[d]) / 3.0;
                    c2[d] = (2.0 * h1[d] + h2[d]) / 3.0;
                }
                return [h0, c1, c2, h2];
            }
            if n.degree == 3 && n.control.len() == 4 {
                let mut out = [[0.0; 4]; 4];
                for (slot, src) in out.iter_mut().enumerate() {
                    let idx = if forward { slot } else { 3 - slot };
                    let w = n.weights.get(idx).copied().unwrap_or(1.0);
                    let p = n.control[idx];
                    *src = [p.x * w, p.y * w, p.z * w, w];
                }
                return out;
            }
        }
        let f0 = eval_h(0.0);
        let f1 = eval_h(1.0 / 3.0);
        let f2 = eval_h(2.0 / 3.0);
        let f3 = eval_h(1.0);
        let mut p1 = [0.0; 4];
        let mut p2 = [0.0; 4];
        for d in 0..4 {
            p1[d] = (-5.0 * f0[d] + 18.0 * f1[d] - 9.0 * f2[d] + 2.0 * f3[d]) / 6.0;
            p2[d] = (2.0 * f0[d] - 9.0 * f1[d] + 18.0 * f2[d] - 5.0 * f3[d]) / 6.0;
        }
        [f0, p1, p2, f3]
    };

    // Parameterize triangle `(u, v, w = 1 - u - v)`:
    // `(0,0) = v_k`, `(1,0) = va_k`, `(0,1) = vb_k`
    let a_fwd = leg_a.0.point_at(0.0).distance(p_vk) <= leg_a.0.point_at(1.0).distance(p_vk);
    let b_fwd = leg_b.0.point_at(0.0).distance(p_vk) <= leg_b.0.point_at(1.0).distance(p_vk);
    let c_fwd = end_arc.0.point_at(0.0).distance(pa_k) <= end_arc.0.point_at(1.0).distance(pa_k);
    let a = to_cubic_h(leg_a.0, a_fwd); // v_k -> va_k
    let c = to_cubic_h(end_arc.0, c_fwd); // va_k -> vb_k
    let b = to_cubic_h(leg_b.0, b_fwd); // v_k -> vb_k
    let mut t111 = [0.0; 4];
    for d in 0..4 {
        t111[d] = 0.25 * (a[1][d] + a[2][d] + b[1][d] + b[2][d] + c[1][d] + c[2][d])
            - (a[0][d] + a[3][d] + c[3][d]) / 6.0;
    }
    let eval_tri = |u: f64, v: f64| -> [f64; 4] {
        let w = 1.0 - u - v;
        let terms: [(f64, [f64; 4]); 10] = [
            (w * w * w, a[0]),
            (3.0 * u * w * w, a[1]),
            (3.0 * u * u * w, a[2]),
            (u * u * u, a[3]),
            (3.0 * v * w * w, b[1]),
            (3.0 * v * v * w, b[2]),
            (v * v * v, b[3]),
            (3.0 * u * u * v, c[1]),
            (3.0 * u * v * v, c[2]),
            (6.0 * u * v * w, t111),
        ];
        let mut acc = [0.0; 4];
        for (coeff, pt) in terms {
            for d in 0..4 {
                acc[d] += coeff * pt[d];
            }
        }
        acc
    };
    let invert_1d = |f: [[f64; 4]; 4]| -> [[f64; 4]; 4] {
        let mut p1 = [0.0; 4];
        let mut p2 = [0.0; 4];
        for d in 0..4 {
            p1[d] = (-5.0 * f[0][d] + 18.0 * f[1][d] - 9.0 * f[2][d] + 2.0 * f[3][d]) / 6.0;
            p2[d] = (2.0 * f[0][d] - 9.0 * f[1][d] + 18.0 * f[2][d] - 5.0 * f[3][d]) / 6.0;
        }
        [f[0], p1, p2, f[3]]
    };
    let mut row_bez = [[[0.0; 4]; 4]; 4];
    for (j, slot) in row_bez.iter_mut().enumerate() {
        let v = j as f64 / 3.0;
        let samples = [
            eval_tri(0.0, v),
            eval_tri(1.0 / 3.0, v),
            eval_tri(2.0 / 3.0, v),
            eval_tri(1.0, v),
        ];
        *slot = invert_1d(samples);
    }
    let mut control = vec![vec![Point3::new(0.0, 0.0, 0.0); 4]; 4];
    let mut weights = vec![vec![1.0; 4]; 4];
    for i in 0..4 {
        let col = invert_1d([row_bez[0][i], row_bez[1][i], row_bez[2][i], row_bez[3][i]]);
        for j in 0..4 {
            let w = col[j][3];
            if !(w.is_finite() && w > 1e-4) {
                return Err(KernelError::Degenerate {
                    what: "triangular setback cap NURBS weight became non-positive",
                });
            }
            control[i][j] = Point3::new(col[j][0] / w, col[j][1] / w, col[j][2] / w);
            weights[i][j] = w;
        }
    }
    let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let nurbs = NurbsSurface::new(3, 3, control, weights, knots.clone(), knots).map_err(|_| {
        KernelError::Degenerate {
            what: "triangular setback cap NURBS surface construction failed",
        }
    })?;
    let surf_def = SurfaceDef::Nurbs(Box::new(nurbs));
    let uv_runs = if !flip_cap {
        [
            (Point2::new(0.0, 0.0), Point2::new(1.0, 0.0), leg_a.0),
            (Point2::new(1.0, 0.0), Point2::new(0.0, 1.0), end_arc.0),
            (Point2::new(0.0, 1.0), Point2::new(0.0, 0.0), leg_b.0),
        ]
    } else {
        [
            (Point2::new(0.0, 0.0), Point2::new(0.0, 1.0), leg_b.0),
            (Point2::new(0.0, 1.0), Point2::new(1.0, 0.0), end_arc.0),
            (Point2::new(1.0, 0.0), Point2::new(0.0, 0.0), leg_a.0),
        ]
    };
    for (c, (uv0, uv1, curve_3d)) in coedges.iter_mut().zip(uv_runs) {
        let (from, to) = match c.sense {
            Sense::Forward => (uv0, uv1),
            Sense::Reversed => (uv1, uv0),
        };
        let cand = cadio_model::PCurve::Line2 { from, to };
        if crate::pcurve::agrees(&surf_def, curve_3d, &cand, sink.tolerance.linear) {
            c.pcurve = Some(cand);
        } else {
            c.pcurve = None;
        }
    }
    let surface = sink.push_surface(surf_def);
    let id = sink.builder.id();
    Ok(Face {
        id,
        surface,
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges,
            split: None,
            internal: false,
        }],
        domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
        tolerance: sink.tolerance,
    })
}

fn rolling_ball_nurbs_blend_law_with_continuity(
    body: &Body,
    edge_id: EntityId,
    law: &RadiusLaw,
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    use crate::surface_eval::SurfaceEval;

    let radius = law.representative();

    let index = body.index();
    let edge = body.edge(edge_id).ok_or(KernelError::Degenerate {
        what: "the blend names an edge this body does not have",
    })?;
    let curve = body
        .curve(edge.curve)
        .ok_or_else(|| refuse(format!("Edge({}) states no curve", edge_id.value())))?
        .clone();
    let faces = index.faces_of_edge(edge_id);
    if faces.len() != 2 {
        return Err(refuse(format!(
            "Edge({}) is bounded by {} faces, expected 2 for a solid blend",
            edge_id.value(),
            faces.len()
        )));
    }
    let face_a = find_face(body, faces[0]).ok_or(KernelError::Degenerate {
        what: "edge references missing face",
    })?;
    let face_b = find_face(body, faces[1]).ok_or(KernelError::Degenerate {
        what: "edge references missing face",
    })?;
    let surf_a = body
        .surface(face_a.surface)
        .ok_or(KernelError::Degenerate {
            what: "face states no surface",
        })?
        .clone();
    let surf_b = body
        .surface(face_b.surface)
        .ok_or(KernelError::Degenerate {
            what: "face states no surface",
        })?
        .clone();

    let (face_a, face_b, surf_a, surf_b) = if matches!(surf_a, SurfaceDef::Plane { .. })
        && !matches!(surf_b, SurfaceDef::Plane { .. })
    {
        (face_b, face_a, surf_b, surf_a)
    } else {
        (face_a, face_b, surf_a, surf_b)
    };

    let closed = edge.vertices[0] == edge.vertices[1]
        || curve.point_at(0.0).distance(curve.point_at(1.0)) <= tolerance.linear * 16.0;

    // Determine convexity at t = 0.5
    let p_mid = curve.point_at(0.5);
    let t_mid = (curve.point_at(0.501) - curve.point_at(0.499))
        .normalized()
        .ok_or_else(|| {
            refuse(format!(
                "Edge({}) has degenerate tangent at midpoint",
                edge_id.value()
            ))
        })?;
    let proj_a_mid = surf_a
        .closest_point(p_mid, face_a.domain, tolerance.linear)
        .ok_or_else(|| {
            refuse(format!(
                "Edge({}) midpoint cannot be projected onto Face({})",
                edge_id.value(),
                face_a.id.value()
            ))
        })?;
    let proj_b_mid = surf_b
        .closest_point(p_mid, face_b.domain, tolerance.linear)
        .ok_or_else(|| {
            refuse(format!(
                "Edge({}) midpoint cannot be projected onto Face({})",
                edge_id.value(),
                face_b.id.value()
            ))
        })?;
    let n_a_mid =
        outward_normal_at(&surf_a, face_a.sense, proj_a_mid.u, proj_a_mid.v).ok_or_else(|| {
            refuse(format!(
                "Face({}) has degenerate normal at Edge({})",
                face_a.id.value(),
                edge_id.value()
            ))
        })?;
    let n_b_mid =
        outward_normal_at(&surf_b, face_b.sense, proj_b_mid.u, proj_b_mid.v).ok_or_else(|| {
            refuse(format!(
                "Face({}) has degenerate normal at Edge({})",
                face_b.id.value(),
                edge_id.value()
            ))
        })?;
    let perp_a = n_a_mid.cross(t_mid).normalized().ok_or_else(|| {
        refuse(format!(
            "Edge({}) tangent is parallel to Face({}) normal",
            edge_id.value(),
            face_a.id.value()
        ))
    })?;
    let step = (radius * 0.05).max(tolerance.linear * 64.0);
    let in_pos = point_inside_face_uv(
        body,
        face_a,
        &surf_a,
        p_mid + perp_a * step,
        step,
        tolerance,
    );
    let in_neg = point_inside_face_uv(
        body,
        face_a,
        &surf_a,
        p_mid + perp_a * (-step),
        step,
        tolerance,
    );
    let inward_a = match (in_pos, in_neg) {
        (true, false) => perp_a,
        (false, true) => perp_a * -1.0,
        _ => {
            // Fallback: use signed distance check
            if perp_a.dot(n_b_mid) < 0.0 {
                perp_a
            } else {
                perp_a * -1.0
            }
        }
    };
    let convex = inward_a.dot(n_b_mid) < 0.0;
    let sign = if convex { -1.0 } else { 1.0 };

    let uv_a_in = surf_a
        .closest_point(p_mid + inward_a * step, face_a.domain, tolerance.linear)
        .map_or((proj_a_mid.u, proj_a_mid.v), |pr| (pr.u, pr.v));
    let perp_b = n_b_mid.cross(t_mid).normalized().unwrap_or(inward_a * -1.0);
    let in_b_pos = point_inside_face_uv(
        body,
        face_b,
        &surf_b,
        p_mid + perp_b * step,
        step,
        tolerance,
    );
    let in_b_neg = point_inside_face_uv(
        body,
        face_b,
        &surf_b,
        p_mid + perp_b * (-step),
        step,
        tolerance,
    );
    let inward_b = match (in_b_pos, in_b_neg) {
        (true, false) => perp_b,
        (false, true) => perp_b * -1.0,
        _ => {
            if (perp_b.dot(n_a_mid) < 0.0) == convex {
                perp_b
            } else {
                perp_b * -1.0
            }
        }
    };
    let uv_b_in = surf_b
        .closest_point(p_mid + inward_b * step, face_b.domain, tolerance.linear)
        .map_or((proj_b_mid.u, proj_b_mid.v), |pr| (pr.u, pr.v));
    let (eval_surf_a, panel_dom_a) = eval_surface_for_edge(&surf_a, uv_a_in);
    let (eval_surf_b, panel_dom_b) = eval_surface_for_edge(&surf_b, uv_b_in);

    // Sample spine t_k in [0, 1] and solve rolling-ball centre C(t_k) via damped Newton.
    // For open edges, march outward from the interior midpoint so endpoints inherit a warm hint.
    let n_samples = adaptive_spine_samples(|t| curve.point_at(t), Some(law), closed, tolerance);
    let mut centers = vec![Point3::new(0.0, 0.0, 0.0); n_samples + 1];
    let mut qa_pts = vec![Point3::new(0.0, 0.0, 0.0); n_samples + 1];
    let mut qb_pts = vec![Point3::new(0.0, 0.0, 0.0); n_samples + 1];

    let solve_k = |k: usize,
                   c_hint: Option<Point3>|
     -> Result<(Point3, Point3, Point3), KernelError> {
        let t = k as f64 / n_samples as f64;
        let pk = curve.point_at(t);
        let h = 1e-4;
        let tk = if closed {
            let tm = if t - h < 0.0 { t - h + 1.0 } else { t - h };
            let tp = if t + h > 1.0 { t + h - 1.0 } else { t + h };
            (curve.point_at(tp) - curve.point_at(tm)).normalized()
        } else {
            (curve.point_at((t + h).min(1.0)) - curve.point_at((t - h).max(0.0))).normalized()
        }
        .ok_or_else(|| {
            refuse(format!(
                "Edge({}) has degenerate tangent at t={t:.3}",
                edge_id.value()
            ))
        })?;

        let solve_station_on = |sa: &SurfaceDef,
                                sb: &SurfaceDef,
                                r_k: f64,
                                c_hint: Option<Point3>|
         -> Result<(Point3, Point3, Point3), KernelError> {
            let mut c = if let Some(pc) = c_hint {
                pc
            } else {
                let pa0 = sa
                    .closest_point(pk, None, tolerance.linear)
                    .ok_or_else(|| refuse("closest_point failed on face_a"))?;
                let pb0 = sb
                    .closest_point(pk, None, tolerance.linear)
                    .ok_or_else(|| refuse("closest_point failed on face_b"))?;
                let na0 = outward_normal_at(sa, face_a.sense, pa0.u, pa0.v).unwrap_or(n_a_mid);
                let nb0 = outward_normal_at(sb, face_b.sense, pb0.u, pb0.v).unwrap_or(n_b_mid);
                let rows = [
                    [na0.x, na0.y, na0.z, na0.dot(Vector3::from(pk)) + sign * r_k],
                    [nb0.x, nb0.y, nb0.z, nb0.dot(Vector3::from(pk)) + sign * r_k],
                    [tk.x, tk.y, tk.z, tk.dot(Vector3::from(pk))],
                ];
                solve3(rows).ok_or_else(|| {
                    refuse(format!(
                        "Edge({}) has tangent/parallel support surfaces at t={t:.3} (singular vertex)",
                        edge_id.value()
                    ))
                })?
            };

            let mut qa = pk;
            let mut qb = pk;
            let mut converged = false;
            for _iter in 0..24 {
                let pa = sa
                    .closest_point(c, None, tolerance.linear * 0.01)
                    .ok_or_else(|| refuse("closest_point failed during Newton on face_a"))?;
                let pb = sb
                    .closest_point(c, None, tolerance.linear * 0.01)
                    .ok_or_else(|| refuse("closest_point failed during Newton on face_b"))?;
                let na = outward_normal_at(sa, face_a.sense, pa.u, pa.v)
                    .ok_or_else(|| refuse("degenerate normal on face_a"))?;
                let nb = outward_normal_at(sb, face_b.sense, pb.u, pb.v)
                    .ok_or_else(|| refuse("degenerate normal on face_b"))?;
                qa = pa.point;
                qb = pb.point;
                let f0 = (c - qa).dot(na) - sign * r_k;
                let f1 = (c - qb).dot(nb) - sign * r_k;
                let f2 = (c - pk).dot(tk);
                let err = f0.abs().max(f1.abs()).max(f2.abs());
                if err <= tolerance.linear * 1e-2 {
                    converged = true;
                    break;
                }
                let Some(dc) = solve3([
                    [na.x, na.y, na.z, -f0],
                    [nb.x, nb.y, nb.z, -f1],
                    [tk.x, tk.y, tk.z, -f2],
                ]) else {
                    break;
                };
                let delta = Vector3::from(dc);
                let mut alpha = 1.0;
                let mut accepted = false;
                for _ in 0..5 {
                    let cand = c + delta * alpha;
                    if let (Some(pa2), Some(pb2)) = (
                        sa.closest_point(cand, None, tolerance.linear * 0.01),
                        sb.closest_point(cand, None, tolerance.linear * 0.01),
                    ) {
                        let na2 = outward_normal_at(sa, face_a.sense, pa2.u, pa2.v).unwrap_or(na);
                        let nb2 = outward_normal_at(sb, face_b.sense, pb2.u, pb2.v).unwrap_or(nb);
                        let e2 = ((cand - pa2.point).dot(na2) - sign * r_k)
                            .abs()
                            .max(((cand - pb2.point).dot(nb2) - sign * r_k).abs())
                            .max((cand - pk).dot(tk).abs());
                        if e2 < err {
                            c = cand;
                            accepted = true;
                            break;
                        }
                    }
                    alpha *= 0.5;
                }
                if !accepted {
                    c = c + delta * 0.25;
                }
            }
            if !converged {
                return Err(refuse(format!(
                    "rolling-ball radius {r_k} failed to converge along Edge({}) at t={t:.3} \
                     (possible radius overflow)",
                    edge_id.value()
                )));
            }
            Ok((c, qa, qb))
        };
        let solve_station =
            |r_k: f64, c_hint: Option<Point3>| -> Result<(Point3, Point3, Point3), KernelError> {
                match solve_station_on(&eval_surf_a, &eval_surf_b, r_k, c_hint) {
                    Ok(sol) => Ok(sol),
                    Err(err) => {
                        if matches!(surf_a, SurfaceDef::Nurbs(_))
                            || matches!(surf_b, SurfaceDef::Nurbs(_))
                        {
                            solve_station_on(&surf_a, &surf_b, r_k, c_hint)
                        } else {
                            Err(err)
                        }
                    }
                }
            };

        if let Some(w) = chord_width {
            let pa0 = eval_surf_a
                .closest_point(pk, None, tolerance.linear)
                .ok_or_else(|| refuse("closest_point failed on face_a"))?;
            let pb0 = eval_surf_b
                .closest_point(pk, None, tolerance.linear)
                .ok_or_else(|| refuse("closest_point failed on face_b"))?;
            let na0 =
                outward_normal_at(&eval_surf_a, face_a.sense, pa0.u, pa0.v).unwrap_or(n_a_mid);
            let nb0 =
                outward_normal_at(&eval_surf_b, face_b.sense, pb0.u, pb0.v).unwrap_or(n_b_mid);
            let sin_half = (0.5 * (1.0 - na0.dot(nb0))).max(1e-6).sqrt();
            let mut r0 = w / (2.0 * sin_half);
            let mut sol0 = solve_station(r0, c_hint)?;
            let mut g0 = sol0.1.distance(sol0.2) - w;
            if g0.abs() > tolerance.linear * 1e-2 {
                let mut r1 = r0 * 1.02;
                let mut sol1 = solve_station(r1, Some(sol0.0))?;
                let mut g1 = sol1.1.distance(sol1.2) - w;
                let mut converged_w = g1.abs() <= tolerance.linear * 16.0;
                for _ in 0..16 {
                    if g1.abs() <= tolerance.linear * 1e-2 || (g1 - g0).abs() <= 1e-14 {
                        sol0 = sol1;
                        converged_w = g1.abs() <= tolerance.linear * 16.0;
                        break;
                    }
                    let r_next = (r1 - g1 * (r1 - r0) / (g1 - g0)).max(tolerance.linear * 4.0);
                    r0 = r1;
                    g0 = g1;
                    sol0 = sol1;
                    r1 = r_next;
                    sol1 = solve_station(r1, Some(sol0.0))?;
                    g1 = sol1.1.distance(sol1.2) - w;
                    if g1.abs() <= tolerance.linear * 1e-2 {
                        sol0 = sol1;
                        converged_w = true;
                        break;
                    }
                }
                if !converged_w && g1.abs() > tolerance.linear * 16.0 {
                    return Err(refuse(format!(
                        "chordal-width fillet w={w} failed to converge on Edge({}) at t={t:.3}",
                        edge_id.value()
                    )));
                }
            }
            Ok(sol0)
        } else {
            let r_k = law.eval(t);
            solve_station(r_k, c_hint)
        }
    };

    if closed {
        let mut prev_c: Option<Point3> = None;
        for k in 0..=n_samples {
            let pk = curve.point_at(k as f64 / n_samples as f64);
            let c_hint =
                prev_c.map(|pc| pc + (pk - curve.point_at((k - 1) as f64 / n_samples as f64)));
            let (c, qa, qb) = solve_k(k, c_hint)?;
            prev_c = Some(c);
            centers[k] = c;
            qa_pts[k] = qa;
            qb_pts[k] = qb;
        }
    } else {
        let mid_k = n_samples / 2;
        let (c_m, qa_m, qb_m) = solve_k(mid_k, None)?;
        centers[mid_k] = c_m;
        qa_pts[mid_k] = qa_m;
        qb_pts[mid_k] = qb_m;
        let mut prev_c = c_m;
        for k in (mid_k + 1)..=n_samples {
            let pk = curve.point_at(k as f64 / n_samples as f64);
            let c_hint = prev_c + (pk - curve.point_at((k - 1) as f64 / n_samples as f64));
            let (c, qa, qb) = solve_k(k, Some(c_hint))?;
            prev_c = c;
            centers[k] = c;
            qa_pts[k] = qa;
            qb_pts[k] = qb;
        }
        let mut prev_c_rev = c_m;
        for k in (0..mid_k).rev() {
            let pk = curve.point_at(k as f64 / n_samples as f64);
            let c_hint = prev_c_rev + (pk - curve.point_at((k + 1) as f64 / n_samples as f64));
            let (c, qa, qb) = solve_k(k, Some(c_hint))?;
            prev_c_rev = c;
            centers[k] = c;
            qa_pts[k] = qa;
            qb_pts[k] = qb;
        }
    }

    if closed {
        centers[n_samples] = centers[0];
        qa_pts[n_samples] = qa_pts[0];
        qb_pts[n_samples] = qb_pts[0];
    }

    // Fit smooth C^2 cubic contact rails and skin rational quadratic-in-v / cubic-in-u NurbsSurface
    let eval_piecewise = |pts: &[Point3], t: f64| -> Point3 {
        let s = (t.clamp(0.0, 1.0) * (pts.len() - 1) as f64).min((pts.len() - 1) as f64);
        let idx = (s.floor() as usize).min(pts.len() - 2);
        let frac = s - idx as f64;
        Point3::new(
            pts[idx].x + (pts[idx + 1].x - pts[idx].x) * frac,
            pts[idx].y + (pts[idx + 1].y - pts[idx].y) * frac,
            pts[idx].z + (pts[idx + 1].z - pts[idx].z) * frac,
        )
    };
    // If `face_a` has a seam edge touching `edge.vertices[0]`, align `t = 0` of the rails with
    // the point on `qa_pts` where `rail_a` crosses that seam edge so the shortened seam stays on `surf_a`.
    let mut t_shift = 0.0;
    if closed {
        let old_v = edge.vertices[0];
        let seam_other = face_a
            .loops
            .iter()
            .flat_map(|l| &l.coedges)
            .filter_map(|c| body.edge(c.edge))
            .find(|e| e.id != edge_id && e.vertices.contains(&old_v))
            .and_then(|e| {
                let other = if e.vertices[0] == old_v {
                    e.vertices[1]
                } else {
                    e.vertices[0]
                };
                Some((body.vertex(old_v)?.point, body.vertex(other)?.point))
            });
        if let Some((p_old, p_other)) = seam_other
            && let Some(seam_dir) = (p_other - p_old).normalized()
        {
            let line_dist = |p: Point3| -> f64 {
                let v = p - p_old;
                (v - seam_dir * v.dot(seam_dir)).length()
            };
            let mut best_t = 0.0;
            let mut best_d = f64::INFINITY;
            for i in 0..512 {
                let t = i as f64 / 512.0;
                let d = line_dist(eval_piecewise(&qa_pts, t));
                if d < best_d {
                    best_d = d;
                    best_t = t;
                }
            }
            let mut lo = best_t - 1.0 / 512.0;
            let mut hi = best_t + 1.0 / 512.0;
            for _ in 0..32 {
                let m1 = lo + (hi - lo) / 3.0;
                let m2 = hi - (hi - lo) / 3.0;
                let d1 = line_dist(eval_piecewise(&qa_pts, m1.rem_euclid(1.0)));
                let d2 = line_dist(eval_piecewise(&qa_pts, m2.rem_euclid(1.0)));
                if d1 < d2 {
                    hi = m2;
                } else {
                    lo = m1;
                }
            }
            t_shift = (0.5 * (lo + hi)).rem_euclid(1.0);
        }
    }

    let spans = if closed {
        48usize
    } else {
        n_samples.clamp(8, 32)
    };
    let n_u = spans + 3;
    let knots_u = uniform_cubic_knots(spans);
    let snap_dom_a = panel_dom_a.or(face_a.domain);
    let snap_dom_b = panel_dom_b.or(face_b.domain);
    let mut ctrl_a = fit_uniform_cubic(
        |t| {
            let u = if closed {
                (t + t_shift).rem_euclid(1.0)
            } else {
                t
            };
            let p = eval_piecewise(&qa_pts, u);
            surf_a
                .closest_point(p, panel_dom_a, tolerance.linear)
                .map_or(p, |pr| pr.point)
        },
        spans,
    )?;
    let mut ctrl_b = fit_uniform_cubic(
        |t| {
            let u = if closed {
                (t + t_shift).rem_euclid(1.0)
            } else {
                t
            };
            let p = eval_piecewise(&qb_pts, u);
            surf_b
                .closest_point(p, panel_dom_b, tolerance.linear)
                .map_or(p, |pr| pr.point)
        },
        spans,
    )?;
    let mut ctrl_c = fit_uniform_cubic(
        |t| {
            let u = if closed {
                (t + t_shift).rem_euclid(1.0)
            } else {
                t
            };
            eval_piecewise(&centers, u)
        },
        spans,
    )?;
    if !closed {
        if matches!(surf_a, SurfaceDef::Nurbs(_)) {
            ctrl_a[0] = surf_a
                .closest_point(qa_pts[0], snap_dom_a, tolerance.linear)
                .map_or(qa_pts[0], |pr| pr.point);
            ctrl_a[n_u - 1] = surf_a
                .closest_point(qa_pts[n_samples], snap_dom_a, tolerance.linear)
                .map_or(qa_pts[n_samples], |pr| pr.point);
        } else {
            ctrl_a[0] = qa_pts[0];
            ctrl_a[n_u - 1] = qa_pts[n_samples];
        }
        if matches!(surf_b, SurfaceDef::Nurbs(_)) {
            ctrl_b[0] = surf_b
                .closest_point(qb_pts[0], snap_dom_b, tolerance.linear)
                .map_or(qb_pts[0], |pr| pr.point);
            ctrl_b[n_u - 1] = surf_b
                .closest_point(qb_pts[n_samples], snap_dom_b, tolerance.linear)
                .map_or(qb_pts[n_samples], |pr| pr.point);
        } else {
            ctrl_b[0] = qb_pts[0];
            ctrl_b[n_u - 1] = qb_pts[n_samples];
        }
        ctrl_c[0] = centers[0];
        ctrl_c[n_u - 1] = centers[n_samples];
    }
    let rail_a_nurbs =
        cadio_model::NurbsCurve::new(3, ctrl_a.clone(), vec![1.0; n_u], knots_u.clone()).map_err(
            |_| KernelError::Degenerate {
                what: "failed to construct cubic NURBS contact rail A",
            },
        )?;
    let rail_b_nurbs =
        cadio_model::NurbsCurve::new(3, ctrl_b.clone(), vec![1.0; n_u], knots_u.clone()).map_err(
            |_| KernelError::Degenerate {
                what: "failed to construct cubic NURBS contact rail B",
            },
        )?;
    let mut ctrl_mid = Vec::with_capacity(n_u);
    let mut w_mid = Vec::with_capacity(n_u);
    for i in 0..n_u {
        let r_i = ctrl_a[i].distance(ctrl_c[i]).max(tolerance.linear);
        let d0 = (ctrl_a[i] - ctrl_c[i]).normalized().unwrap_or(n_a_mid);
        let d2 = (ctrl_b[i] - ctrl_c[i]).normalized().unwrap_or(n_b_mid);
        let cos_half = (0.5 * (1.0 + d0.dot(d2))).max(1e-6).sqrt();
        let bisector = (d0 + d2).normalized().unwrap_or(d0);
        ctrl_mid.push(ctrl_c[i] + bisector * (r_i / cos_half));
        w_mid.push(cos_half);
    }
    let (ribbon_nurbs, g2_sections) = match continuity {
        BlendContinuity::G1Circular => {
            let knots_v = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
            let mut control = Vec::with_capacity(n_u);
            let mut weights = Vec::with_capacity(n_u);
            for i in 0..n_u {
                control.push(vec![ctrl_a[i], ctrl_mid[i], ctrl_b[i]]);
                weights.push(vec![1.0, w_mid[i], 1.0]);
            }
            let surf =
                NurbsSurface::new(3, 2, control, weights, knots_u, knots_v).map_err(|_| {
                    KernelError::Degenerate {
                        what: "rolling-ball NURBS ribbon surface construction failed",
                    }
                })?;
            (surf, None)
        }
        BlendContinuity::G2Curvature => {
            let (surf, secs) = build_g2_ribbon_nurbs(
                &surf_a,
                face_a.sense,
                &surf_b,
                face_b.sense,
                &ctrl_a,
                &ctrl_b,
                &ctrl_c,
                n_a_mid,
                n_b_mid,
                knots_u,
                tolerance,
            )?;
            (surf, Some(secs))
        }
    };
    let ribbon_surf = SurfaceDef::Nurbs(Box::new(ribbon_nurbs.clone()));

    // Parting: build SplitCurves on face_a and face_b and relimit via face_split::split_face
    let ctx = parting::PartingContext::default();
    let dom_a = parting::PartingContext::face_domain(body, face_a);
    let dom_b = parting::PartingContext::face_domain(body, face_b);
    let rail_a_curve = CurveDef::Nurbs(rail_a_nurbs);
    let rail_b_curve = CurveDef::Nurbs(rail_b_nurbs);
    let pc_a =
        parting::PartingContext::project_curve_pcurve(&surf_a, dom_a, &rail_a_curve, tolerance)
            .ok_or_else(|| {
                refuse(format!(
                    "failed to project parting rail onto Face({})",
                    face_a.id.value()
                ))
            })?;
    let pc_b =
        parting::PartingContext::project_curve_pcurve(&surf_b, dom_b, &rail_b_curve, tolerance)
            .ok_or_else(|| {
                refuse(format!(
                    "failed to project parting rail onto Face({})",
                    face_b.id.value()
                ))
            })?;
    let is_seam_to_seam = |surf: &SurfaceDef, pc: &cadio_model::PCurve| -> bool {
        let (pu, pv) = surf.period();
        let p0 = pc.point_at(0.0);
        let p1 = pc.point_at(1.0);
        pu.is_some_and(|period| (p1.x - p0.x).abs() > 0.5 * period)
            || pv.is_some_and(|period| (p1.y - p0.y).abs() > 0.5 * period)
    };
    let seam_a = closed && is_seam_to_seam(&surf_a, &pc_a);
    let seam_b = closed && is_seam_to_seam(&surf_b, &pc_b);
    let split_a =
        crate::face_split::SplitCurve::new(rail_a_curve.clone(), pc_a.clone(), closed && !seam_a);
    let split_b =
        crate::face_split::SplitCurve::new(rail_b_curve.clone(), pc_b.clone(), closed && !seam_b);

    let mut split_body = body.clone();
    for target_id in [face_a.id, face_b.id] {
        let Some(surf) = find_face(&split_body, target_id)
            .and_then(|f| split_body.surface(f.surface))
            .cloned()
        else {
            continue;
        };
        let dom = find_face(&split_body, target_id)
            .and_then(|f| parting::PartingContext::face_domain(&split_body, f));
        let mut updates: Vec<(usize, usize, cadio_model::PCurve)> = Vec::new();
        if let Some(f) = find_face(&split_body, target_id) {
            for (li, l) in f.loops.iter().enumerate() {
                for (ci, c) in l.coedges.iter().enumerate() {
                    if c.pcurve.is_none()
                        && let Some(e) = split_body.edge(c.edge)
                        && let Some(ec) = split_body.curve(e.curve)
                        && let Some(pc) =
                            parting::PartingContext::project_curve_pcurve(&surf, dom, ec, tolerance)
                    {
                        updates.push((li, ci, pc));
                    }
                }
            }
        }
        if let Some(f) = split_body
            .shells
            .iter_mut()
            .flat_map(|s| s.faces.iter_mut())
            .find(|f| f.id == target_id)
        {
            for (li, ci, pc) in updates {
                f.loops[li].coedges[ci].pcurve = Some(pc);
            }
        }
    }

    let pick_kept_subface = |res: &crate::face_split::FaceSplitResult| -> Option<Face> {
        pick_relimit_subface(res, Some(&curve), p_mid, tolerance.linear)
    };

    // Helper for seam-to-seam periodic face relimitation (when `split_face` cannot split
    // across a periodic seam directly): shorten the seam edge and replace `edge_id` with `rail`.
    let relimit_or_seam = |face: &Face,
                           surf: &SurfaceDef,
                           dom: Option<Domain>,
                           split: &crate::face_split::SplitCurve,
                           rail_curve: &CurveDef,
                           pc: &cadio_model::PCurve,
                           is_seam: bool|
     -> Result<(Face, Option<Body>, [bool; 2]), KernelError> {
        let face_has_seam = {
            let mut seen = BTreeSet::new();
            face.loops
                .iter()
                .flat_map(|l| &l.coedges)
                .any(|c| !seen.insert(c.edge.value()))
        };
        if !is_seam
            && !face_has_seam
            && let Ok(res) =
                ctx.relimit_face(&split_body, face.id, std::slice::from_ref(split), tolerance)
            && let Some(kept) = pick_kept_subface(&res)
        {
            return Ok((kept, Some(res.sheet), [false, false]));
        }
        if !is_seam {
            let mut need_leg = [false, false];
            let mut leg_splits: Vec<crate::face_split::SplitCurve> = Vec::with_capacity(3);
            if !closed {
                let uv_ends: [Option<Point2>; 2] = {
                    let mut ends = [None, None];
                    if let Some(split_f) = find_face(&split_body, face.id) {
                        for c in split_f.loops.iter().flat_map(|l| &l.coedges) {
                            if c.edge == edge_id
                                && let Some(ref epc) = c.pcurve
                            {
                                ends = [Some(epc.point_at(0.0)), Some(epc.point_at(1.0))];
                                break;
                            }
                        }
                    }
                    ends
                };
                let dist_to_other_edges = |q: Point3| -> f64 {
                    let mut best_d = f64::INFINITY;
                    for c in face.loops.iter().flat_map(|l| &l.coedges) {
                        if c.edge == edge_id {
                            continue;
                        }
                        if let Some(e) = body.edge(c.edge)
                            && let Some(ec) = body.curve(e.curve)
                        {
                            for i in 0..=16 {
                                let d = ec.point_at(i as f64 / 16.0).distance(q);
                                best_d = best_d.min(d);
                            }
                        }
                    }
                    best_d
                };
                let point_on_face = |q: Point3| -> bool {
                    if let Some(frame) = frame_of(body, face.id) {
                        return inside_face(body, face.id, frame, q, tolerance.linear * 32.0);
                    }
                    if point_inside_face_uv(body, face, surf, q, tolerance.linear * 32.0, tolerance)
                    {
                        return true;
                    }
                    if face.loops.len() == 1
                        && let Some(d) = dom
                        && let Some(pr) = surf.closest_point(q, Some(d), tolerance.linear * 32.0)
                        && pr.point.distance(q) <= tolerance.linear * 64.0
                    {
                        let v_in =
                            pr.v >= d.v0 - tolerance.linear && pr.v <= d.v1 + tolerance.linear;
                        let u_in =
                            pr.u >= d.u0 - tolerance.linear && pr.u <= d.u1 + tolerance.linear;
                        return u_in && v_in;
                    }
                    false
                };
                for (k, u_rail) in [(0usize, 0.0), (1usize, 1.0)] {
                    let q_k = rail_curve.point_at(u_rail);
                    if dist_to_other_edges(q_k) > tolerance.linear * 32.0
                        && point_on_face(q_k)
                        && let Some(p_vk) = body.vertex(edge.vertices[k]).map(|v| v.point)
                    {
                        need_leg[k] = true;
                        let uv_vk = uv_ends[k].unwrap_or_else(|| {
                            use crate::surface_eval::SurfaceEval;
                            surf.closest_point(p_vk, dom, tolerance.linear)
                                .map_or(Point2::new(0.0, 0.0), |pr| Point2::new(pr.u, pr.v))
                        });
                        let leg = build_setback_leg_split(
                            surf,
                            dom,
                            p_vk,
                            q_k,
                            uv_vk,
                            pc.point_at(u_rail),
                            tolerance,
                        )?;
                        leg_splits.push(leg);
                    }
                }
                if need_leg[0] && need_leg[1] && leg_splits.len() == 2 {
                    let dist_curve_to_other_edges = |cv: &CurveDef, skip_start: bool| -> f64 {
                        let mut best = f64::INFINITY;
                        let start_i = if skip_start { 2 } else { 0 };
                        for i in start_i..=16 {
                            let pt = cv.point_at(i as f64 / 16.0);
                            best = best.min(dist_to_other_edges(pt));
                        }
                        best
                    };
                    let leg0_clear = dist_curve_to_other_edges(&leg_splits[0].curve_3d, true)
                        > tolerance.linear * 8.0;
                    let rail_clear =
                        dist_curve_to_other_edges(rail_curve, false) > tolerance.linear * 8.0;
                    let leg1_clear = dist_curve_to_other_edges(&leg_splits[1].curve_3d, true)
                        > tolerance.linear * 8.0;
                    if leg0_clear && rail_clear && leg1_clear {
                        let mut sheet = split_body.clone();
                        let next_base = first_free_id(&sheet) + 2000;
                        let q0_pt = rail_curve.point_at(0.0);
                        let q1_pt = rail_curve.point_at(1.0);
                        let va0_s = EntityId::new(next_base);
                        let va1_s = EntityId::new(next_base + 1);
                        sheet.vertices.push(Vertex {
                            id: va0_s,
                            point: q0_pt,
                            tolerance,
                        });
                        sheet.vertices.push(Vertex {
                            id: va1_s,
                            point: q1_pt,
                            tolerance,
                        });
                        let mut push_s_edge =
                            |cv: CurveDef, vs: [EntityId; 2], idx_off: u64| -> EntityId {
                                let eid = EntityId::new(next_base + 10 + idx_off);
                                let cref = CurveRef(sheet.curves.len());
                                sheet.curves.push(cv);
                                sheet.edges.push(Edge {
                                    id: eid,
                                    curve: cref,
                                    vertices: vs,
                                    tolerance,
                                });
                                eid
                            };
                        let leg0_e = push_s_edge(
                            leg_splits[0].curve_3d.clone(),
                            [edge.vertices[0], va0_s],
                            0,
                        );
                        let rail_e = push_s_edge(rail_curve.clone(), [va0_s, va1_s], 1);
                        let leg1_e = push_s_edge(
                            leg_splits[1].curve_3d.clone(),
                            [edge.vertices[1], va1_s],
                            2,
                        );
                        let mut new_face = face.clone();
                        let mut replaced = false;
                        for l in &mut new_face.loops {
                            let mut nc = Vec::with_capacity(l.coedges.len() + 2);
                            for c in &l.coedges {
                                if c.edge == edge_id {
                                    replaced = true;
                                    match c.sense {
                                        Sense::Forward => {
                                            nc.push(Coedge {
                                                edge: leg0_e,
                                                sense: Sense::Forward,
                                                pcurve: None,
                                            });
                                            nc.push(Coedge {
                                                edge: rail_e,
                                                sense: Sense::Forward,
                                                pcurve: None,
                                            });
                                            nc.push(Coedge {
                                                edge: leg1_e,
                                                sense: Sense::Reversed,
                                                pcurve: None,
                                            });
                                        }
                                        Sense::Reversed => {
                                            nc.push(Coedge {
                                                edge: leg1_e,
                                                sense: Sense::Forward,
                                                pcurve: None,
                                            });
                                            nc.push(Coedge {
                                                edge: rail_e,
                                                sense: Sense::Reversed,
                                                pcurve: None,
                                            });
                                            nc.push(Coedge {
                                                edge: leg0_e,
                                                sense: Sense::Reversed,
                                                pcurve: None,
                                            });
                                        }
                                    }
                                } else {
                                    nc.push(c.clone());
                                }
                            }
                            l.coedges = nc;
                        }
                        if replaced {
                            return Ok((new_face, Some(sheet), need_leg));
                        }
                    }
                }
                if need_leg[0] || need_leg[1] {
                    let mut ordered_splits = Vec::with_capacity(3);
                    let mut leg_iter = leg_splits.into_iter();
                    if need_leg[0]
                        && let Some(l0) = leg_iter.next()
                    {
                        ordered_splits.push(l0);
                    }
                    ordered_splits.push(split.clone());
                    if need_leg[1]
                        && let Some(l1) = leg_iter.next()
                    {
                        ordered_splits.push(l1);
                    }
                    if let Ok(res) =
                        ctx.relimit_face(&split_body, face.id, &ordered_splits, tolerance)
                        && let Some(kept) = pick_kept_subface(&res)
                    {
                        return Ok((kept, Some(res.sheet), need_leg));
                    }
                }
            }
            if !need_leg[0]
                && !need_leg[1]
                && let Ok(res) =
                    ctx.relimit_face(&split_body, face.id, std::slice::from_ref(split), tolerance)
                && let Some(kept) = pick_kept_subface(&res)
            {
                return Ok((kept, Some(res.sheet), [false, false]));
            }
        }
        if !closed {
            return Err(refuse(format!(
                "parting relimit failed on open Face({}) along Edge({})",
                face.id.value(),
                edge_id.value()
            )));
        }
        // Seam-to-seam relimit: for a periodic cylinder band with a seam edge, split into 2 closed
        // loops (`[kept_rim]` and `[rail]`) and drop the seam edge so `tessellate::band_rings`
        // stitches the exact `edge_cache` polylines cleanly.
        let mut sheet = split_body.clone();
        let rail_pt = rail_curve.point_at(0.0);
        let new_v = EntityId::new(first_free_id(&sheet) + 1000);
        sheet.vertices.push(Vertex {
            id: new_v,
            point: rail_pt,
            tolerance,
        });
        let new_rail_e = EntityId::new(first_free_id(&sheet) + 1001);
        let rail_cref = CurveRef(sheet.curves.len());
        sheet.curves.push(rail_curve.clone());
        sheet.edges.push(Edge {
            id: new_rail_e,
            curve: rail_cref,
            vertices: [new_v, new_v],
            tolerance,
        });
        let mut new_face = face.clone();
        let mut kept_coedges: Vec<Coedge> = Vec::new();
        for l in &face.loops {
            for c in &l.coedges {
                if c.edge == edge_id {
                    continue;
                }
                if let Some(e) = sheet.edge(c.edge)
                    && e.vertices[0] == e.vertices[1]
                {
                    kept_coedges.push(c.clone());
                }
            }
        }
        if !kept_coedges.is_empty() && face.loops.len() == 1 {
            new_face.loops = vec![
                Loop {
                    coedges: kept_coedges,
                    split: None,
                    internal: false,
                },
                Loop {
                    coedges: vec![Coedge {
                        edge: new_rail_e,
                        sense: Sense::Reversed,
                        pcurve: Some(pc.clone()),
                    }],
                    split: None,
                    internal: false,
                },
            ];
        } else {
            let old_v = edge.vertices[0];
            for l in &mut new_face.loops {
                for c in &mut l.coedges {
                    if c.edge == edge_id {
                        c.edge = new_rail_e;
                        c.pcurve = Some(pc.clone());
                    } else if let Some(idx) = sheet.edges.iter().position(|e| e.id == c.edge) {
                        let mut changed = false;
                        for v in &mut sheet.edges[idx].vertices {
                            if *v == old_v {
                                *v = new_v;
                                changed = true;
                            }
                        }
                        if changed {
                            let [ev0, ev1] = sheet.edges[idx].vertices;
                            let p0 = sheet.vertex(ev0).map(|v| v.point);
                            let p1 = sheet.vertex(ev1).map(|v| v.point);
                            if let (Some(p0), Some(p1)) = (p0, p1) {
                                let cref = CurveRef(sheet.curves.len());
                                sheet.curves.push(line_between(p0, p1));
                                sheet.edges[idx].curve = cref;
                            }
                        }
                    }
                }
            }
        }
        Ok((new_face, Some(sheet), [false, false]))
    };

    let (kept_a, sheet_a_opt, need_leg_a) = relimit_or_seam(
        face_a,
        &surf_a,
        dom_a,
        &split_a,
        &rail_a_curve,
        &pc_a,
        seam_a,
    )?;
    let (kept_b, sheet_b_opt, need_leg_b) = relimit_or_seam(
        face_b,
        &surf_b,
        dom_b,
        &split_b,
        &rail_b_curve,
        &pc_b,
        seam_b,
    )?;
    let sheet_a = sheet_a_opt.expect("sheet_a");
    let sheet_b = sheet_b_opt.expect("sheet_b");
    let mid_face_end = [
        !closed && (need_leg_a[0] || need_leg_b[0]),
        !closed && (need_leg_a[1] || need_leg_b[1]),
    ];

    // Assemble & sew the kept subfaces + ribbon into a new closed Body
    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        vertices: body
            .vertices
            .iter()
            .filter(|v| {
                (v.id != edge.vertices[0] || mid_face_end[0])
                    && (v.id != edge.vertices[1] || mid_face_end[1])
            })
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|e| e.id != edge_id)
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };

    let sew_edge = |sink: &mut Sink,
                    sheet: &Body,
                    se_id: EntityId|
     -> Result<(EntityId, bool), KernelError> {
        let se = sheet.edge(se_id).ok_or(KernelError::Degenerate {
            what: "split sheet missing edge",
        })?;
        let p0 = sheet
            .vertex(se.vertices[0])
            .map(|v| v.point)
            .ok_or(KernelError::Degenerate {
                what: "split sheet missing vertex",
            })?;
        let p1 = sheet
            .vertex(se.vertices[1])
            .map(|v| v.point)
            .ok_or(KernelError::Degenerate {
                what: "split sheet missing vertex",
            })?;
        let sc = sheet.curve(se.curve).ok_or(KernelError::Degenerate {
            what: "split sheet missing curve",
        })?;
        let pm = sc.point_at(0.5);
        let reach = tolerance.linear * 32.0;
        for existing in &sink.edges {
            let ep0 = sink.point_of(existing.vertices[0]);
            let ep1 = sink.point_of(existing.vertices[1]);
            let epm = sink.curves.get(existing.curve.0).map(|c| c.point_at(0.5));
            if let (Some(ep0), Some(ep1), Some(epm)) = (ep0, ep1, epm)
                && epm.distance(pm) <= reach
            {
                if ep0.distance(p0) <= reach && ep1.distance(p1) <= reach {
                    return Ok((existing.id, false));
                }
                if ep0.distance(p1) <= reach && ep1.distance(p0) <= reach {
                    return Ok((existing.id, true));
                }
            }
        }
        let v0 = sink.vertex_at(p0);
        let v1 = sink.vertex_at(p1);
        let new_id = sink.push_edge(sc.clone(), [v0, v1]);
        Ok((new_id, false))
    };

    let rebuild_subface = |sink: &mut Sink,
                           sheet: &Body,
                           sub: &Face,
                           orig_id: EntityId|
     -> Result<Face, KernelError> {
        let mut loops = Vec::with_capacity(sub.loops.len());
        for l in &sub.loops {
            let mut coedges = Vec::with_capacity(l.coedges.len());
            for c in &l.coedges {
                let (eid, flipped) = sew_edge(sink, sheet, c.edge)?;
                let sense = if flipped { c.sense.flipped() } else { c.sense };
                let pc = c
                    .pcurve
                    .as_ref()
                    .map(|p| if flipped { flip_pcurve(p) } else { p.clone() });
                coedges.push(Coedge {
                    edge: eid,
                    sense,
                    pcurve: pc,
                });
            }
            loops.push(Loop {
                coedges,
                split: l.split,
                internal: l.internal,
            });
        }
        let orig = find_face(body, orig_id).ok_or(KernelError::Degenerate {
            what: "missing original face",
        })?;
        Ok(Face {
            id: orig_id,
            surface: orig.surface,
            sense: orig.sense,
            loops,
            domain: sub.domain,
            tolerance: orig.tolerance,
        })
    };

    let mut new_face_a = rebuild_subface(&mut sink, &sheet_a, &kept_a, face_a.id)?;
    let mut new_face_b = rebuild_subface(&mut sink, &sheet_b, &kept_b, face_b.id)?;
    ensure_face_pcurves(&sink, &mut new_face_a, tolerance);
    ensure_face_pcurves(&sink, &mut new_face_b, tolerance);

    let first_new_id = first_free_id(body);
    let find_rail_edge = |face: &Face, rail_curve: &CurveDef| -> Result<EntityId, KernelError> {
        let pm = rail_curve.point_at(0.5);
        face.loops
            .iter()
            .flat_map(|l| &l.coedges)
            .map(|c| c.edge)
            .filter(|eid| eid.value() >= first_new_id)
            .filter_map(|eid| {
                let e = sink.edges.iter().find(|e| e.id == eid)?;
                let epm = sink.curves.get(e.curve.0)?.point_at(0.5);
                Some((epm.distance(pm), eid))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, eid)| eid)
            .ok_or(KernelError::Degenerate {
                what: "minted rail edge not found in sink",
            })
    };
    let rail_edge_a = find_rail_edge(&new_face_a, &rail_a_curve)?;
    let rail_edge_b = find_rail_edge(&new_face_b, &rail_b_curve)?;

    // Determine ribbon sense against face_a's rail midpoint
    let rib_n_mid = ribbon_surf
        .eval(0.5, 0.0)
        .normal
        .normalized()
        .unwrap_or(n_a_mid);
    let rib_sense = if rib_n_mid.dot(n_a_mid) >= 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };

    // Match senses opposite to kept_a and kept_b
    let sense_in_face = |face: &Face, eid: EntityId| -> Sense {
        face.loops
            .iter()
            .flat_map(|l| &l.coedges)
            .find(|c| c.edge == eid)
            .map_or(Sense::Forward, |c| c.sense.flipped())
    };
    let rail_b_coedges: Vec<Coedge> = if !closed {
        vec![Coedge {
            edge: rail_edge_b,
            sense: sense_in_face(&new_face_b, rail_edge_b),
            pcurve: Some(cadio_model::PCurve::Line2 {
                from: Point2::new(0.0, 1.0),
                to: Point2::new(1.0, 1.0),
            }),
        }]
    } else {
        let mut list: Vec<Coedge> = new_face_b
            .loops
            .iter()
            .flat_map(|l| &l.coedges)
            .filter(|c| c.edge.value() >= first_new_id)
            .rev()
            .map(|c| {
                let mut pc = None;
                if let Some(e) = sink.edges.iter().find(|e| e.id == c.edge)
                    && let Some(cv) = sink.curves.get(e.curve.0)
                {
                    let p25 = cv.point_at(0.25);
                    let d_fwd = p25.distance(ribbon_surf.eval(0.25, 1.0).point);
                    let d_rev = p25.distance(ribbon_surf.eval(0.75, 1.0).point);
                    let max_err = if e.vertices[0] == e.vertices[1] {
                        let rev = d_rev < d_fwd;
                        let mut err = 0.0f64;
                        for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                            let u = if rev { 1.0 - t } else { t };
                            err = err.max(cv.point_at(t).distance(ribbon_surf.eval(u, 1.0).point));
                        }
                        if err <= tolerance.linear {
                            pc = Some(if rev {
                                cadio_model::PCurve::Line2 {
                                    from: Point2::new(1.0, 1.0),
                                    to: Point2::new(0.0, 1.0),
                                }
                            } else {
                                cadio_model::PCurve::Line2 {
                                    from: Point2::new(0.0, 1.0),
                                    to: Point2::new(1.0, 1.0),
                                }
                            });
                        }
                        err
                    } else {
                        f64::INFINITY
                    };
                    if pc.is_none() || max_err > tolerance.linear {
                        pc = parting::PartingContext::project_curve_pcurve(
                            &ribbon_surf,
                            Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
                            cv,
                            tolerance,
                        );
                    }
                }
                Coedge {
                    edge: c.edge,
                    sense: c.sense.flipped(),
                    pcurve: pc,
                }
            })
            .collect();
        if list.is_empty() {
            list.push(Coedge {
                edge: rail_edge_b,
                sense: sense_in_face(&new_face_b, rail_edge_b),
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(0.0, 1.0),
                    to: Point2::new(1.0, 1.0),
                }),
            });
        }
        list
    };
    let rib_seam_curve = make_cross_section_curve(
        ctrl_a[0],
        ctrl_b[0],
        ctrl_mid[0],
        w_mid[0],
        g2_sections.as_ref().map(|s| &s[0]),
    )?;
    let mut rib_nurbs_ext = ribbon_nurbs.clone();
    if !closed {
        for side in [
            crate::nurbs_ops::SurfaceSide::LowU,
            crate::nurbs_ops::SurfaceSide::HighU,
        ] {
            extrapolate_surface_if_low_span(&mut rib_nurbs_ext, side, 0.05);
        }
    }
    for side in [
        crate::nurbs_ops::SurfaceSide::LowV,
        crate::nurbs_ops::SurfaceSide::HighV,
    ] {
        extrapolate_surface_if_low_span(&mut rib_nurbs_ext, side, 0.05);
    }
    let (r_du, r_dv) = rib_nurbs_ext.domain();
    let rib_dom = Domain::new(r_du[0], r_du[1], r_dv[0], r_dv[1]);
    let rib_surf_ext = SurfaceDef::Nurbs(Box::new(rib_nurbs_ext));
    let v_low = rib_surf_ext
        .closest_point(rail_a_curve.point_at(0.5), Some(rib_dom), tolerance.linear)
        .map_or(r_dv[0], |p| p.v);
    let v_high = rib_surf_ext
        .closest_point(rail_b_curve.point_at(0.5), Some(rib_dom), tolerance.linear)
        .map_or(r_dv[1], |p| p.v);

    let rib_surf_ref = sink.push_surface(rib_surf_ext);
    let mut ribbon_coedges: Vec<Coedge> = Vec::new();
    let mut ra_sense = sense_in_face(&new_face_a, rail_edge_a);
    if closed && matches!(surf_b, SurfaceDef::Plane { .. }) {
        // Align `ra_sense` with the outward CCW winding of `new_face_b` so `wind_outward`
        // keeps `new_face_b` and the ribbon halves with opposite coedge senses on `eb0`/`eb1`.
        let p0 = rail_b_curve.point_at(0.0);
        let p1 = rail_b_curve.point_at(0.25);
        let p2 = rail_b_curve.point_at(0.5);
        let area_n = (p1 - p0).cross(p2 - p0);
        let ccw_b = area_n.dot(n_b_mid) >= 0.0;
        ra_sense = if ccw_b {
            Sense::Forward
        } else {
            Sense::Reversed
        };
    }
    ribbon_coedges.push(Coedge {
        edge: rail_edge_a,
        sense: ra_sense,
        pcurve: if closed {
            Some(cadio_model::PCurve::Line2 {
                from: Point2::new(r_du[0], v_low),
                to: Point2::new(r_du[1], v_low),
            })
        } else {
            None
        },
    });
    struct OpenEndArc {
        old_vertex: EntityId,
        arc_edge: EntityId,
        pa: Point3,
        pb: Point3,
    }
    type SetbackEndCapInfo = (
        EntityId,
        Point3,
        EntityId,
        Point3,
        EntityId,
        CurveDef,
        Sense,
    );
    let mut open_end_arcs: Vec<OpenEndArc> = Vec::new();
    let mut open_end_info: Option<[SetbackEndCapInfo; 2]> = None;
    if !closed {
        let ra_verts_0 = sink
            .edges
            .iter()
            .find(|e| e.id == rail_edge_a)
            .map(|e| e.vertices)
            .unwrap_or([EntityId::new(0), EntityId::new(0)]);
        let ra_starts_at_0 = sink
            .point_of(ra_verts_0[0])
            .unwrap_or(ctrl_a[0])
            .distance(ctrl_a[0])
            <= sink
                .point_of(ra_verts_0[1])
                .unwrap_or(ctrl_a[n_u - 1])
                .distance(ctrl_a[0]);
        let (ra_u0, ra_u1) = if ra_starts_at_0 {
            (r_du[0], r_du[1])
        } else {
            (r_du[1], r_du[0])
        };
        if let Some(first) = ribbon_coedges.first_mut() {
            first.pcurve = Some(cadio_model::PCurve::Line2 {
                from: Point2::new(ra_u0, v_low),
                to: Point2::new(ra_u1, v_low),
            });
        }
    }
    if closed {
        let va = sink.vertex_at(rail_a_curve.point_at(0.0));
        let vb = sink.vertex_at(rail_b_curve.point_at(0.0));
        let rib_seam_edge = sink.push_edge(rib_seam_curve, [va, vb]);
        ribbon_coedges.push(Coedge {
            edge: rib_seam_edge,
            sense: Sense::Forward,
            pcurve: Some(cadio_model::PCurve::Line2 {
                from: Point2::new(r_du[1], v_low),
                to: Point2::new(r_du[1], v_high),
            }),
        });
        for c in &rail_b_coedges {
            let mut c = c.clone();
            if let Some(cadio_model::PCurve::Line2 { from, to }) = c.pcurve {
                c.pcurve = Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(from.x, v_high),
                    to: Point2::new(to.x, v_high),
                });
            }
            ribbon_coedges.push(c);
        }
        ribbon_coedges.push(Coedge {
            edge: rib_seam_edge,
            sense: Sense::Reversed,
            pcurve: Some(cadio_model::PCurve::Line2 {
                from: Point2::new(r_du[0], v_low),
                to: Point2::new(r_du[0], v_high),
            }),
        });
    } else {
        let ra_verts = sink
            .edges
            .iter()
            .find(|e| e.id == rail_edge_a)
            .map(|e| e.vertices)
            .ok_or(KernelError::Degenerate {
                what: "rail_edge_a missing in sink",
            })?;
        let (va0, va1) = {
            let p0 = sink.point_of(ra_verts[0]).unwrap_or(ctrl_a[0]);
            let p1 = sink.point_of(ra_verts[1]).unwrap_or(ctrl_a[n_u - 1]);
            if p0.distance(ctrl_a[0]) <= p1.distance(ctrl_a[0]) {
                (ra_verts[0], ra_verts[1])
            } else {
                (ra_verts[1], ra_verts[0])
            }
        };
        let rb_verts = sink
            .edges
            .iter()
            .find(|e| e.id == rail_edge_b)
            .map(|e| e.vertices)
            .ok_or(KernelError::Degenerate {
                what: "rail_edge_b missing in sink",
            })?;
        let (vb0, vb1) = {
            let p0 = sink.point_of(rb_verts[0]).unwrap_or(ctrl_b[0]);
            let p1 = sink.point_of(rb_verts[1]).unwrap_or(ctrl_b[n_u - 1]);
            if p0.distance(ctrl_b[0]) <= p1.distance(ctrl_b[0]) {
                (rb_verts[0], rb_verts[1])
            } else {
                (rb_verts[1], rb_verts[0])
            }
        };
        let pa0_snap = sink.point_of(va0).unwrap_or(ctrl_a[0]);
        let pb0_snap = sink.point_of(vb0).unwrap_or(ctrl_b[0]);
        let pa1_snap = sink.point_of(va1).unwrap_or(ctrl_a[n_u - 1]);
        let pb1_snap = sink.point_of(vb1).unwrap_or(ctrl_b[n_u - 1]);
        let end_arc_0_curve = make_cross_section_curve(
            pa0_snap,
            pb0_snap,
            ctrl_mid[0],
            w_mid[0],
            g2_sections.as_ref().map(|s| &s[0]),
        )?;
        let end_arc_1_curve = make_cross_section_curve(
            pa1_snap,
            pb1_snap,
            ctrl_mid[n_u - 1],
            w_mid[n_u - 1],
            g2_sections.as_ref().map(|s| &s[n_u - 1]),
        )?;
        let end_arc_0 = sink.push_edge(end_arc_0_curve.clone(), [va0, vb0]);
        let end_arc_1 = sink.push_edge(end_arc_1_curve.clone(), [va1, vb1]);
        let ra_end = if ra_sense == Sense::Forward {
            ra_verts[1]
        } else {
            ra_verts[0]
        };
        let end_at_1 = ra_end == va1;
        let (u_end_1, u_end_0) = if end_at_1 {
            (r_du[1], r_du[0])
        } else {
            (r_du[0], r_du[1])
        };
        let (end_1_e, vb_end, end_0_e, vb_start) = if end_at_1 {
            (end_arc_1, vb1, end_arc_0, vb0)
        } else {
            (end_arc_0, vb0, end_arc_1, vb1)
        };
        ribbon_coedges.push(Coedge {
            edge: end_1_e,
            sense: Sense::Forward,
            pcurve: Some(cadio_model::PCurve::Line2 {
                from: Point2::new(u_end_1, v_low),
                to: Point2::new(u_end_1, v_high),
            }),
        });
        let rb_dir = if rb_verts[0] == vb_end {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        let (rb_u0, rb_u1) = if rb_verts[0] == vb0 {
            (r_du[0], r_du[1])
        } else {
            (r_du[1], r_du[0])
        };
        for c in &rail_b_coedges {
            let mut c = c.clone();
            if c.edge == rail_edge_b {
                c.sense = rb_dir;
                c.pcurve = Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(rb_u0, v_high),
                    to: Point2::new(rb_u1, v_high),
                });
            } else {
                c.pcurve = None;
            }
            ribbon_coedges.push(c);
        }
        let _ = vb_start;
        ribbon_coedges.push(Coedge {
            edge: end_0_e,
            sense: Sense::Reversed,
            pcurve: Some(cadio_model::PCurve::Line2 {
                from: Point2::new(u_end_0, v_low),
                to: Point2::new(u_end_0, v_high),
            }),
        });
        for (k, ((_va_k, pa_k), (_vb_k, pb_k), end_arc_k)) in [
            ((va0, pa0_snap), (vb0, pb0_snap), end_arc_0),
            ((va1, pa1_snap), (vb1, pb1_snap), end_arc_1),
        ]
        .into_iter()
        .enumerate()
        {
            if !mid_face_end[k] {
                open_end_arcs.push(OpenEndArc {
                    old_vertex: edge.vertices[k],
                    arc_edge: end_arc_k,
                    pa: pa_k,
                    pb: pb_k,
                });
            }
        }
        let cap_arc_sense_0 = if end_at_1 {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        let cap_arc_sense_1 = if end_at_1 {
            Sense::Reversed
        } else {
            Sense::Forward
        };
        open_end_info = Some([
            (
                va0,
                pa0_snap,
                vb0,
                pb0_snap,
                end_arc_0,
                end_arc_0_curve,
                cap_arc_sense_0,
            ),
            (
                va1,
                pa1_snap,
                vb1,
                pb1_snap,
                end_arc_1,
                end_arc_1_curve,
                cap_arc_sense_1,
            ),
        ]);
    }
    let mut split_bot_pairs: Vec<(EntityId, [EntityId; 2], bool)> = Vec::new();
    let mut split_trans_pairs: Vec<(EntityId, Coedge, Coedge)> = Vec::new();
    let mut extra_faces: Vec<Face> = Vec::new();
    if let Some(end_info) = open_end_info {
        let mut resolve_leg = |sink: &mut Sink,
                               kept_face: &Face,
                               sheet: &Body,
                               orig_face: &Face,
                               need_leg: bool,
                               v_k: EntityId,
                               vx_k: EntityId,
                               px_k: Point3|
         -> Result<(EntityId, bool, CurveDef), KernelError> {
            let reach = tolerance.linear * 64.0;
            let p_vk = sink
                .point_of(v_k)
                .or_else(|| body.vertex(v_k).map(|v| v.point))
                .ok_or(KernelError::Degenerate {
                    what: "setback cap vertex missing",
                })?;
            if need_leg {
                for l in &kept_face.loops {
                    for c in &l.coedges {
                        if let Some(e) = sink.edges.iter().find(|e| e.id == c.edge)
                            && let Some(curve) = sink.curves.get(e.curve.0).cloned()
                        {
                            let p0 = sink.point_of(e.vertices[0]);
                            let p1 = sink.point_of(e.vertices[1]);
                            if let (Some(p0), Some(p1)) = (p0, p1) {
                                if p0.distance(p_vk) <= reach && p1.distance(px_k) <= reach {
                                    return Ok((e.id, true, curve));
                                }
                                if p0.distance(px_k) <= reach && p1.distance(p_vk) <= reach {
                                    return Ok((e.id, false, curve));
                                }
                            }
                        }
                    }
                }
                return Err(refuse("setback leg missing from relimited face"));
            }
            // Otherwise `px_k` fell on a transverse edge `e_trans` touching `v_k` in `orig_face`.
            let e_trans = orig_face
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .filter_map(|c| body.edge(c.edge))
                .find(|e| e.id != edge_id && e.vertices.contains(&v_k))
                .ok_or_else(|| refuse("transverse edge at setback vertex missing"))?;
            let v_far = if e_trans.vertices[0] == v_k {
                e_trans.vertices[1]
            } else {
                e_trans.vertices[0]
            };
            let p_vfar = body
                .vertex(v_far)
                .map(|v| v.point)
                .ok_or(KernelError::Degenerate {
                    what: "transverse edge far vertex missing",
                })?;
            let seg_keep = kept_face
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .filter_map(|c| sink.edges.iter().find(|e| e.id == c.edge))
                .find(|e| {
                    let p0 = sink.point_of(e.vertices[0]);
                    let p1 = sink.point_of(e.vertices[1]);
                    matches!((p0, p1), (Some(a), Some(b))
                        if (a.distance(px_k) <= reach && b.distance(p_vfar) <= reach)
                            || (a.distance(p_vfar) <= reach && b.distance(px_k) <= reach))
                })
                .cloned()
                .ok_or_else(|| refuse("split transverse keep segment missing"))?;
            let orig_ec = body.curve(e_trans.curve).ok_or(KernelError::Degenerate {
                what: "transverse edge missing curve",
            })?;
            let mut best_cap: Option<(f64, EntityId)> = None;
            for se in &sheet.edges {
                let (Some(p0), Some(p1), Some(sc)) = (
                    sheet.vertex(se.vertices[0]).map(|v| v.point),
                    sheet.vertex(se.vertices[1]).map(|v| v.point),
                    sheet.curve(se.curve),
                ) else {
                    continue;
                };
                if (p0.distance(p_vk) <= reach && p1.distance(px_k) <= reach)
                    || (p0.distance(px_k) <= reach && p1.distance(p_vk) <= reach)
                {
                    let mid = sc.point_at(0.5);
                    let d = (0..=16)
                        .map(|i| orig_ec.point_at(i as f64 / 16.0).distance(mid))
                        .fold(f64::INFINITY, f64::min);
                    if best_cap.is_none_or(|(bd, _)| d < bd) {
                        best_cap = Some((d, se.id));
                    }
                }
            }
            let (_, seg_cap_sid) =
                best_cap.ok_or_else(|| refuse("split transverse cap segment missing"))?;
            let (seg_cap_id, _) = sew_edge(sink, sheet, seg_cap_sid)?;
            let seg_cap_e = sink
                .edges
                .iter()
                .find(|e| e.id == seg_cap_id)
                .cloned()
                .ok_or(KernelError::Degenerate {
                    what: "sewn setback cap segment missing",
                })?;
            let seg_cap_curve =
                sink.curves
                    .get(seg_cap_e.curve.0)
                    .cloned()
                    .ok_or(KernelError::Degenerate {
                        what: "setback cap segment curve missing",
                    })?;
            let cap_vk_to_vx = sink
                .point_of(seg_cap_e.vertices[0])
                .is_some_and(|p| p.distance(p_vk) <= reach);
            let keep_vx_to_far = sink
                .point_of(seg_keep.vertices[0])
                .is_some_and(|p| p.distance(px_k) <= reach);
            let c_vk_vx = Coedge {
                edge: seg_cap_e.id,
                sense: if cap_vk_to_vx {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
                pcurve: None,
            };
            let c_vx_far = Coedge {
                edge: seg_keep.id,
                sense: if keep_vx_to_far {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
                pcurve: None,
            };
            if e_trans.vertices[0] == v_k {
                split_trans_pairs.push((e_trans.id, c_vk_vx, c_vx_far));
            } else {
                let mut c_far_vx = c_vx_far;
                c_far_vx.sense = c_far_vx.sense.flipped();
                let mut c_vx_vk = c_vk_vx;
                c_vx_vk.sense = c_vx_vk.sense.flipped();
                split_trans_pairs.push((e_trans.id, c_far_vx, c_vx_vk));
            }
            let _ = vx_k;
            Ok((seg_cap_e.id, cap_vk_to_vx, seg_cap_curve))
        };

        for (k, (va_k, pa_k, vb_k, pb_k, end_arc_k, end_arc_k_curve, cap_arc_sense)) in
            end_info.into_iter().enumerate()
        {
            if !mid_face_end[k] {
                continue;
            }
            let v_k = edge.vertices[k];
            let p_vk = sink
                .point_of(v_k)
                .or_else(|| body.vertex(v_k).map(|v| v.point))
                .ok_or(KernelError::Degenerate {
                    what: "mid-face setback cap vertex missing",
                })?;
            let (leg_a_id, leg_a_vk_to_va, leg_a_curve) = resolve_leg(
                &mut sink,
                &new_face_a,
                &sheet_a,
                face_a,
                need_leg_a[k],
                v_k,
                va_k,
                pa_k,
            )?;
            let (leg_b_id, leg_b_vk_to_vb, leg_b_curve) = resolve_leg(
                &mut sink,
                &new_face_b,
                &sheet_b,
                face_b,
                need_leg_b[k],
                v_k,
                vb_k,
                pb_k,
            )?;
            let leg_b_vb_to_vk = !leg_b_vk_to_vb;
            let cap_face = build_triangular_setback_cap_face(
                &mut sink,
                p_vk,
                pa_k,
                pb_k,
                (
                    &leg_a_curve,
                    Coedge {
                        edge: leg_a_id,
                        sense: if leg_a_vk_to_va {
                            Sense::Forward
                        } else {
                            Sense::Reversed
                        },
                        pcurve: None,
                    },
                    leg_a_vk_to_va,
                ),
                (
                    &end_arc_k_curve,
                    Coedge {
                        edge: end_arc_k,
                        sense: cap_arc_sense,
                        pcurve: None,
                    },
                ),
                (
                    &leg_b_curve,
                    Coedge {
                        edge: leg_b_id,
                        sense: if leg_b_vb_to_vk {
                            Sense::Forward
                        } else {
                            Sense::Reversed
                        },
                        pcurve: None,
                    },
                    leg_b_vb_to_vk,
                ),
            )?;
            extra_faces.push(cap_face);
        }
    }
    if closed
        && let Ok((rib_0, rib_1)) = crate::nurbs_ops::split_surface_u(&ribbon_nurbs, 0.5)
        && let Some(ra_idx) = sink.edges.iter().position(|e| e.id == rail_edge_a)
        && let Some(CurveDef::Nurbs(ra_nurbs)) =
            sink.curves.get(sink.edges[ra_idx].curve.0).cloned()
        && let Ok((ra_0, ra_1)) = crate::nurbs_ops::split_curve(&ra_nurbs, 0.5)
        && let CurveDef::Nurbs(ref rb_nurbs) = rail_b_curve
        && let Ok((rb_0, rb_1)) = crate::nurbs_ops::split_curve(rb_nurbs, 0.5)
    {
        let va0 = sink.vertex_at(ra_0.point_at(0.0));
        let va1 = sink.vertex_at(ra_0.point_at(1.0));
        let vb0 = sink.vertex_at(rb_0.point_at(0.0));
        let vb1 = sink.vertex_at(rb_0.point_at(1.0));
        let ea0 = sink.push_edge(CurveDef::Nurbs(ra_0.clone()), [va0, va1]);
        let ea1 = sink.push_edge(CurveDef::Nurbs(ra_1.clone()), [va1, va0]);
        let eb0 = sink.push_edge(CurveDef::Nurbs(rb_0.clone()), [vb0, vb1]);
        let eb1 = sink.push_edge(CurveDef::Nurbs(rb_1.clone()), [vb1, vb0]);

        // Replace `rail_edge_a` in `new_face_a` with `[ea0, ea1]`
        let replace_edge_in_face = |face: &mut Face, old_e: EntityId, pair: [EntityId; 2]| {
            for l in &mut face.loops {
                let mut new_coedges = Vec::with_capacity(l.coedges.len() + 1);
                for c in &l.coedges {
                    if c.edge == old_e {
                        match c.sense {
                            Sense::Forward => {
                                new_coedges.push(Coedge {
                                    edge: pair[0],
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                                new_coedges.push(Coedge {
                                    edge: pair[1],
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                            }
                            Sense::Reversed => {
                                new_coedges.push(Coedge {
                                    edge: pair[1],
                                    sense: Sense::Reversed,
                                    pcurve: None,
                                });
                                new_coedges.push(Coedge {
                                    edge: pair[0],
                                    sense: Sense::Reversed,
                                    pcurve: None,
                                });
                            }
                        }
                    } else {
                        new_coedges.push(c.clone());
                    }
                }
                l.coedges = new_coedges;
            }
        };
        let old_b_sense = rail_b_coedges
            .first()
            .map_or(Sense::Forward, |c| c.sense.flipped());
        if rail_b_coedges.len() == 1 {
            replace_edge_in_face(&mut new_face_b, rail_b_coedges[0].edge, [eb0, eb1]);
        } else if let Some(l) = {
            let idx = new_face_b
                .loops
                .iter()
                .position(|l| l.coedges.iter().any(|c| c.edge == rail_edge_b))
                .unwrap_or(0);
            new_face_b.loops.get_mut(idx)
        } {
            l.coedges = match old_b_sense {
                Sense::Forward => vec![
                    Coedge {
                        edge: eb0,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: eb1,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                ],
                Sense::Reversed => vec![
                    Coedge {
                        edge: eb1,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                    Coedge {
                        edge: eb0,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ],
            };
        }
        let mut f_b_has_eb0_sense = None;
        for l in &new_face_b.loops {
            for c in &l.coedges {
                if c.edge == eb0 {
                    f_b_has_eb0_sense = Some(c.sense);
                }
            }
        }
        if f_b_has_eb0_sense == Some(ra_sense.flipped()) {
            for l in &mut new_face_b.loops {
                l.coedges.reverse();
                for c in &mut l.coedges {
                    c.sense = c.sense.flipped();
                }
            }
        }

        // Split any periodic 2-loop Cylinder (`new_face_a` or `new_face_b`) whose rail wraps `TAU`
        // into two non-periodic 180° NURBS half-cylinder faces so `tessellate::trimmed_patch_cached`
        // stitches every edge from `edge_cache` watertightly.
        type SplitRimPair = (EntityId, [EntityId; 2], bool);
        #[allow(clippy::too_many_arguments)]
        let split_periodic_cyl_face = |sink: &mut Sink,
                                       face: &mut Face,
                                       surf: &SurfaceDef,
                                       excluded_edges: &[EntityId],
                                       r0_nurbs: &cadio_model::NurbsCurve,
                                       r1_nurbs: &cadio_model::NurbsCurve,
                                       e0: EntityId,
                                       e1: EntityId,
                                       v0: EntityId,
                                       v1: EntityId,
                                       edge_sense_in_ribbon: Sense|
         -> Option<(Face, SplitRimPair)> {
            let SurfaceDef::Cylinder {
                origin,
                axis,
                radius: cyl_r,
            } = *surf
            else {
                return None;
            };
            let axis_u = axis.normalized()?;
            let other_edges: Vec<EntityId> = face
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .map(|c| c.edge)
                .filter(|eid| !excluded_edges.contains(eid))
                .collect();
            if other_edges.len() != 1 {
                return None;
            }
            let other_e_id = other_edges[0];
            let other_idx = sink.edges.iter().position(|e| e.id == other_e_id)?;
            let other_curve = sink.curves.get(sink.edges[other_idx].curve.0)?.clone();
            if sink.edges[other_idx].vertices[0] != sink.edges[other_idx].vertices[1] {
                return None;
            }
            let (right, up) = CurveDef::basis(axis_u);
            let ang_of = |p: Point3| (p - origin).dot(up).atan2((p - origin).dot(right));
            let a0 = ang_of(r0_nurbs.point_at(0.0));
            let a_mid_ra = ang_of(r0_nurbs.point_at(0.5));
            let a1 = ang_of(r0_nurbs.point_at(1.0));
            let d_to_mid = (a_mid_ra - a0).rem_euclid(TAU);
            let da0 = if d_to_mid <= std::f64::consts::PI {
                let mut d = (a1 - a0).rem_euclid(TAU);
                if d < 1e-6 {
                    d = TAU;
                }
                d
            } else {
                let mut d = (a1 - a0).rem_euclid(TAU) - TAU;
                if d > -1e-6 {
                    d = -TAU;
                }
                d
            };
            let da1 = if da0 > 0.0 { TAU - da0 } else { -TAU - da0 };

            let (c_bot_0, c_bot_1) = match other_curve {
                CurveDef::Circle {
                    centre: c_bot,
                    radius: r_bot,
                    ..
                } => {
                    let c_bot_dir = if da0 > 0.0 { axis_u } else { axis_u * -1.0 };
                    let (b_right, b_up) = CurveDef::basis(c_bot_dir);
                    let p_ra0 = r0_nurbs.point_at(0.0);
                    let rad_0 = (p_ra0 - origin) - axis_u * (p_ra0 - origin).dot(axis_u);
                    let s_bot_0 = rad_0.dot(b_up).atan2(rad_0.dot(b_right));
                    (
                        CurveDef::Circle {
                            centre: c_bot,
                            normal: c_bot_dir,
                            radius: r_bot,
                            start: s_bot_0,
                            span: da0.abs(),
                        },
                        CurveDef::Circle {
                            centre: c_bot,
                            normal: c_bot_dir,
                            radius: r_bot,
                            start: s_bot_0 + da0.abs(),
                            span: TAU - da0.abs(),
                        },
                    )
                }
                CurveDef::Nurbs(ref oc) => {
                    let eval_oc = |t: f64| {
                        let [lo, hi] = oc.domain();
                        oc.point_at(lo + (hi - lo) * t.rem_euclid(1.0))
                    };
                    let ang_diff = |a: f64, b: f64| {
                        let mut d = (a - b).rem_euclid(TAU);
                        if d > std::f64::consts::PI {
                            d -= TAU;
                        }
                        d.abs()
                    };
                    let find_t = |target_a: f64| -> f64 {
                        let mut best_t = 0.0;
                        let mut best_d = f64::INFINITY;
                        for i in 0..256 {
                            let t = i as f64 / 256.0;
                            let d = ang_diff(ang_of(eval_oc(t)), target_a);
                            if d < best_d {
                                best_d = d;
                                best_t = t;
                            }
                        }
                        let mut lo = best_t - 1.0 / 256.0;
                        let mut hi = best_t + 1.0 / 256.0;
                        for _ in 0..32 {
                            let m1 = lo + (hi - lo) / 3.0;
                            let m2 = hi - (hi - lo) / 3.0;
                            if ang_diff(ang_of(eval_oc(m1)), target_a)
                                < ang_diff(ang_of(eval_oc(m2)), target_a)
                            {
                                hi = m2;
                            } else {
                                lo = m1;
                            }
                        }
                        0.5 * (lo + hi)
                    };
                    let t0 = find_t(a0).rem_euclid(1.0);
                    let t1 = find_t(a1).rem_euclid(1.0);
                    let d_oc_step = {
                        let mut d =
                            (ang_of(eval_oc(t0 + 0.01)) - ang_of(eval_oc(t0))).rem_euclid(TAU);
                        if d > std::f64::consts::PI {
                            d -= TAU;
                        }
                        d
                    };
                    let same_dir = (d_oc_step >= 0.0) == (da0 >= 0.0);
                    let span_fwd = if same_dir {
                        let mut s = (t1 - t0).rem_euclid(1.0);
                        if s < 1e-6 {
                            s = 1.0;
                        }
                        s
                    } else {
                        let mut s = (t0 - t1).rem_euclid(1.0);
                        if s < 1e-6 {
                            s = 1.0;
                        }
                        -s
                    };
                    let span_rem = if same_dir {
                        1.0 - span_fwd
                    } else {
                        -(1.0 + span_fwd)
                    };
                    let sp = 24usize;
                    let n_u_oc = sp + 3;
                    let knots_oc = uniform_cubic_knots(sp);
                    let p_b0 = eval_oc(t0);
                    let p_b1 = eval_oc(t1);
                    let mut ctrl0 = fit_uniform_cubic(|s| eval_oc(t0 + span_fwd * s), sp).ok()?;
                    ctrl0[0] = p_b0;
                    ctrl0[n_u_oc - 1] = p_b1;
                    let mut ctrl1 = fit_uniform_cubic(|s| eval_oc(t1 + span_rem * s), sp).ok()?;
                    ctrl1[0] = p_b1;
                    ctrl1[n_u_oc - 1] = p_b0;
                    (
                        CurveDef::Nurbs(
                            cadio_model::NurbsCurve::new(
                                3,
                                ctrl0,
                                vec![1.0; n_u_oc],
                                knots_oc.clone(),
                            )
                            .ok()?,
                        ),
                        CurveDef::Nurbs(
                            cadio_model::NurbsCurve::new(3, ctrl1, vec![1.0; n_u_oc], knots_oc)
                                .ok()?,
                        ),
                    )
                }
                _ => return None,
            };

            let pb0 = c_bot_0.point_at(0.0);
            let pb1 = c_bot_0.point_at(1.0);
            let vb_0 = sink.vertex_at(pb0);
            let vb_1 = sink.vertex_at(pb1);
            let e_bot_0 = sink.push_edge(c_bot_0, [vb_0, vb_1]);
            let e_bot_1 = sink.push_edge(c_bot_1, [vb_1, vb_0]);
            let ew_0 = sink.push_edge(line_between(pb0, r0_nurbs.point_at(0.0)), [vb_0, v0]);
            let ew_1 = sink.push_edge(line_between(pb1, r0_nurbs.point_at(1.0)), [vb_1, v1]);

            let mut z_min = (pb0 - origin).dot(axis_u).min((pb1 - origin).dot(axis_u));
            let mut z_max = (pb0 - origin).dot(axis_u).max((pb1 - origin).dot(axis_u));
            for i in 0..=128 {
                let t = i as f64 / 128.0;
                for z in [
                    (r0_nurbs.point_at(t) - origin).dot(axis_u),
                    (r1_nurbs.point_at(t) - origin).dot(axis_u),
                    (sink.curves[sink.edges.iter().find(|e| e.id == e_bot_0)?.curve.0].point_at(t)
                        - origin)
                        .dot(axis_u),
                    (sink.curves[sink.edges.iter().find(|e| e.id == e_bot_1)?.curve.0].point_at(t)
                        - origin)
                        .dot(axis_u),
                ] {
                    z_min = z_min.min(z);
                    z_max = z_max.max(z);
                }
            }
            let z0 = z_min - cyl_r * 0.1;
            let z1 = z_max + cyl_r * 0.1;
            let face_sense = face.sense;
            let make_cyl_half = |sink: &mut Sink,
                                 a0: f64,
                                 da: f64,
                                 eb: EntityId,
                                 ea: EntityId,
                                 sw_a: EntityId,
                                 sw_b: EntityId|
             -> Option<Face> {
                let w_q = (da.abs() * 0.25).cos().max(1e-4);
                let pts = [0.0, 0.25, 0.5, 0.75, 1.0];
                let ws = [1.0, w_q, 1.0, w_q, 1.0];
                let mut ctrl = Vec::with_capacity(5);
                let mut wts = Vec::with_capacity(5);
                for (idx_p, &f) in pts.iter().enumerate() {
                    let ang = a0 + da * f;
                    let scale = if idx_p % 2 == 1 { cyl_r / w_q } else { cyl_r };
                    let radial = (right * ang.cos() + up * ang.sin()) * scale;
                    ctrl.push(vec![
                        origin + radial + axis_u * z0,
                        origin + radial + axis_u * z1,
                    ]);
                    wts.push(vec![ws[idx_p], ws[idx_p]]);
                }
                let ns = NurbsSurface::new(
                    2,
                    1,
                    ctrl,
                    wts,
                    vec![0.0, 0.0, 0.0, 0.5, 0.5, 1.0, 1.0, 1.0],
                    vec![0.0, 0.0, 1.0, 1.0],
                )
                .ok()?;
                let (du, dv) = ns.domain();
                let dom = Domain::new(du[0], du[1], dv[0], dv[1]);
                let sdef = SurfaceDef::Nurbs(Box::new(ns));
                let mid_ang = a0 + da * 0.5;
                let mid_radial = right * mid_ang.cos() + up * mid_ang.sin();
                let p_mid = origin + mid_radial * cyl_r + axis_u * (0.5 * (z0 + z1));
                let n_eval = sdef
                    .closest_point(p_mid, None, tolerance.linear)
                    .map_or(mid_radial, |pr| sdef.eval(pr.u, pr.v).normal);
                let sense = if n_eval.dot(mid_radial) >= 0.0 {
                    face_sense
                } else {
                    face_sense.flipped()
                };
                let theta = da.abs() * 0.25;
                let tan_half_theta = (theta * 0.5).tan().max(1e-12);
                let a_mid = a0 + 0.5 * da;
                let uv_of = |p: Point3| -> Point2 {
                    let rel = p - origin;
                    let v = ((rel.dot(axis_u) - z0) / (z1 - z0)).clamp(0.0, 1.0);
                    let ang = rel.dot(up).atan2(rel.dot(right));
                    let mut d_ang = (ang - a_mid).rem_euclid(TAU);
                    if d_ang > std::f64::consts::PI {
                        d_ang -= TAU;
                    }
                    let f = (0.5 + d_ang / da).clamp(0.0, 1.0);
                    let u = if f <= 0.5 {
                        let a = 2.0 * theta * (2.0 * f);
                        let s = 0.5 * (1.0 + ((a - theta) * 0.5).tan() / tan_half_theta);
                        0.5 * s
                    } else {
                        let a = 2.0 * theta * (2.0 * f - 1.0);
                        let s = 0.5 * (1.0 + ((a - theta) * 0.5).tan() / tan_half_theta);
                        0.5 + 0.5 * s
                    };
                    Point2::new(u.clamp(0.0, 1.0), v)
                };
                let line_pc = |eid: EntityId, u_const: f64| -> Option<cadio_model::PCurve> {
                    let e = sink.edges.iter().find(|e| e.id == eid)?;
                    let cv = sink.curves.get(e.curve.0)?;
                    let v0 = ((cv.point_at(0.0) - origin).dot(axis_u) - z0) / (z1 - z0);
                    let v1 = ((cv.point_at(1.0) - origin).dot(axis_u) - z0) / (z1 - z0);
                    Some(cadio_model::PCurve::Line2 {
                        from: Point2::new(u_const, v0),
                        to: Point2::new(u_const, v1),
                    })
                };
                let curve_pc = |eid: EntityId| -> Option<cadio_model::PCurve> {
                    let e = sink.edges.iter().find(|e| e.id == eid)?;
                    let cv = sink.curves.get(e.curve.0)?;
                    let n_pc = 96usize;
                    let pts_uv: Vec<Point2> = (0..=n_pc)
                        .map(|i| uv_of(cv.point_at(i as f64 / n_pc as f64)))
                        .collect();
                    let sp_pc = 48usize;
                    let n_u_pc = sp_pc + 3;
                    let ctrl_3d = fit_uniform_cubic(
                        |t| {
                            let s = (t.clamp(0.0, 1.0) * n_pc as f64).min(n_pc as f64);
                            let idx = (s.floor() as usize).min(n_pc - 1);
                            let frac = s - idx as f64;
                            let x = pts_uv[idx].x + (pts_uv[idx + 1].x - pts_uv[idx].x) * frac;
                            let y = pts_uv[idx].y + (pts_uv[idx + 1].y - pts_uv[idx].y) * frac;
                            Point3::new(x, y, 0.0)
                        },
                        sp_pc,
                    )
                    .ok()?;
                    let ctrl_2d: Vec<Point2> =
                        ctrl_3d.into_iter().map(|p| Point2::new(p.x, p.y)).collect();
                    let knots_pc = uniform_cubic_knots(sp_pc);
                    let nc2 =
                        cadio_model::NurbsCurve2::new(3, ctrl_2d, vec![1.0; n_u_pc], knots_pc)
                            .ok()?;
                    Some(cadio_model::PCurve::Nurbs2(nc2))
                };
                let pc_eb = curve_pc(eb);
                let pc_sb = line_pc(sw_b, 1.0);
                let pc_ea = curve_pc(ea);
                let pc_sa = line_pc(sw_a, 0.0);
                let sref = sink.push_surface(sdef);
                let coedges = if edge_sense_in_ribbon == Sense::Forward {
                    vec![
                        Coedge {
                            edge: eb,
                            sense: Sense::Forward,
                            pcurve: pc_eb,
                        },
                        Coedge {
                            edge: sw_b,
                            sense: Sense::Forward,
                            pcurve: pc_sb,
                        },
                        Coedge {
                            edge: ea,
                            sense: Sense::Reversed,
                            pcurve: pc_ea,
                        },
                        Coedge {
                            edge: sw_a,
                            sense: Sense::Reversed,
                            pcurve: pc_sa,
                        },
                    ]
                } else {
                    vec![
                        Coedge {
                            edge: sw_a,
                            sense: Sense::Forward,
                            pcurve: pc_sa,
                        },
                        Coedge {
                            edge: ea,
                            sense: Sense::Forward,
                            pcurve: pc_ea,
                        },
                        Coedge {
                            edge: sw_b,
                            sense: Sense::Reversed,
                            pcurve: pc_sb,
                        },
                        Coedge {
                            edge: eb,
                            sense: Sense::Reversed,
                            pcurve: pc_eb,
                        },
                    ]
                };
                Some(Face {
                    id: sink.builder.id(),
                    surface: sref,
                    sense,
                    loops: vec![Loop {
                        coedges,
                        split: None,
                        internal: false,
                    }],
                    domain: Some(dom),
                    tolerance,
                })
            };
            let w0 = make_cyl_half(sink, a0, da0, e_bot_0, e0, ew_0, ew_1)?;
            let w1 = make_cyl_half(sink, a0 + da0, da1, e_bot_1, e1, ew_1, ew_0)?;
            let w0_bot_sense = w0
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .find(|c| c.edge == e_bot_0)
                .map_or(Sense::Forward, |c| c.sense);
            let old_bot_sense = body
                .shells
                .iter()
                .flat_map(|s| &s.faces)
                .filter(|f| f.id != face.id)
                .flat_map(|f| f.loops.iter())
                .flat_map(|l| l.coedges.iter())
                .find(|c| c.edge == other_e_id)
                .map_or(Sense::Forward, |c| c.sense);
            let bot_flipped = old_bot_sense == w0_bot_sense;
            *face = w0;
            Some((w1, (other_e_id, [e_bot_0, e_bot_1], bot_flipped)))
        };

        if seam_a
            && let Some((w1, pair_info)) = split_periodic_cyl_face(
                &mut sink,
                &mut new_face_a,
                &surf_a,
                &[rail_edge_a],
                &ra_0,
                &ra_1,
                ea0,
                ea1,
                va0,
                va1,
                ra_sense,
            )
        {
            extra_faces.push(w1);
            split_bot_pairs.push(pair_info);
        } else {
            let rail_a_count = new_face_a
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .filter(|c| c.edge.value() >= first_new_id)
                .count();
            if rail_a_count <= 1 {
                replace_edge_in_face(&mut new_face_a, rail_edge_a, [ea0, ea1]);
            } else if let Some(l) = {
                let idx = new_face_a
                    .loops
                    .iter()
                    .position(|l| l.coedges.iter().any(|c| c.edge == rail_edge_a))
                    .unwrap_or(0);
                new_face_a.loops.get_mut(idx)
            } {
                let sense_a = ra_sense.flipped();
                l.coedges = match sense_a {
                    Sense::Forward => vec![
                        Coedge {
                            edge: ea0,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: ea1,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                    ],
                    Sense::Reversed => vec![
                        Coedge {
                            edge: ea1,
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                        Coedge {
                            edge: ea0,
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                };
            }
        }

        if seam_b
            && let Some((w1, pair_info)) = split_periodic_cyl_face(
                &mut sink,
                &mut new_face_b,
                &surf_b,
                &[eb0, eb1],
                &rb_0,
                &rb_1,
                eb0,
                eb1,
                vb0,
                vb1,
                ra_sense.flipped(),
            )
        {
            extra_faces.push(w1);
            split_bot_pairs.push(pair_info);
        }

        let seam_0_curve = CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(
                rib_0.degree_v,
                rib_0.control[0].clone(),
                rib_0.weights[0].clone(),
                rib_0.knots_v.clone(),
            )
            .expect("seam_0"),
        );
        let last_u = rib_0.control.len() - 1;
        let seam_1_curve = CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(
                rib_0.degree_v,
                rib_0.control[last_u].clone(),
                rib_0.weights[last_u].clone(),
                rib_0.knots_v.clone(),
            )
            .expect("seam_1"),
        );
        let es0 = sink.push_edge(seam_0_curve, [va0, vb0]);
        let es1 = sink.push_edge(seam_1_curve, [va1, vb1]);

        let make_half = |sink: &mut Sink,
                         mut half_surf: NurbsSurface,
                         ea: EntityId,
                         eb: EntityId,
                         s_start: EntityId,
                         s_end: EntityId|
         -> Face {
            let ([u0, u1], [v0, v1]) = half_surf.domain();
            for side in [
                crate::nurbs_ops::SurfaceSide::LowU,
                crate::nurbs_ops::SurfaceSide::HighU,
                crate::nurbs_ops::SurfaceSide::LowV,
                crate::nurbs_ops::SurfaceSide::HighV,
            ] {
                extrapolate_surface_if_low_span(&mut half_surf, side, 0.02);
            }
            let (du, dv) = half_surf.domain();
            let dom = Domain::new(du[0], du[1], dv[0], dv[1]);
            let sdef = SurfaceDef::Nurbs(Box::new(half_surf));
            let s_end_e = if ra_sense == Sense::Forward {
                s_end
            } else {
                s_start
            };
            let s_start_e = if ra_sense == Sense::Forward {
                s_start
            } else {
                s_end
            };
            let (u_start, u_end) = if ra_sense == Sense::Forward {
                (u0, u1)
            } else {
                (u1, u0)
            };
            let eb_sense = ra_sense.flipped();
            let sref = sink.push_surface(sdef);
            let loop_ = Loop {
                coedges: vec![
                    Coedge {
                        edge: ea,
                        sense: ra_sense,
                        pcurve: Some(cadio_model::PCurve::Line2 {
                            from: Point2::new(u0, v0),
                            to: Point2::new(u1, v0),
                        }),
                    },
                    Coedge {
                        edge: s_end_e,
                        sense: Sense::Forward,
                        pcurve: Some(cadio_model::PCurve::Line2 {
                            from: Point2::new(u_end, v0),
                            to: Point2::new(u_end, v1),
                        }),
                    },
                    Coedge {
                        edge: eb,
                        sense: eb_sense,
                        pcurve: Some(cadio_model::PCurve::Line2 {
                            from: Point2::new(u0, v1),
                            to: Point2::new(u1, v1),
                        }),
                    },
                    Coedge {
                        edge: s_start_e,
                        sense: Sense::Reversed,
                        pcurve: Some(cadio_model::PCurve::Line2 {
                            from: Point2::new(u_start, v0),
                            to: Point2::new(u_start, v1),
                        }),
                    },
                ],
                split: None,
                internal: false,
            };
            Face {
                id: sink.builder.id(),
                surface: sref,
                sense: rib_sense,
                loops: vec![loop_],
                domain: Some(dom),
                tolerance,
            }
        };
        let f0 = make_half(&mut sink, rib_0, ea0, eb0, es0, es1);
        let f1 = make_half(&mut sink, rib_1, ea1, eb1, es1, es0);
        if let Some(f0_eb_sense) = f0
            .loops
            .iter()
            .flat_map(|l| &l.coedges)
            .find(|c| c.edge == eb0)
            .map(|c| c.sense)
        {
            let fb_eb_sense = new_face_b
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .find(|c| c.edge == eb0)
                .map(|c| c.sense);
            if fb_eb_sense == Some(f0_eb_sense) {
                for l in &mut new_face_b.loops {
                    l.coedges.reverse();
                    for c in &mut l.coedges {
                        c.sense = c.sense.flipped();
                    }
                }
            }
        }
        extra_faces.push(f0);
        extra_faces.push(f1);
    } else {
        let ribbon_face = Face {
            id: sink.builder.id(),
            surface: rib_surf_ref,
            sense: rib_sense,
            loops: vec![Loop {
                coedges: ribbon_coedges,
                split: None,
                internal: false,
            }],
            domain: Some(rib_dom),
            tolerance,
        };
        extra_faces.push(ribbon_face);
    }

    let mut occupants: Vec<Vec<Face>> = Vec::with_capacity(body.shells.len());
    let mut ribbon_shell = 0usize;
    for (s_idx, shell) in body.shells.iter().enumerate() {
        let mut faces_out = Vec::with_capacity(shell.faces.len() + 1);
        for f in &shell.faces {
            if f.id == face_a.id {
                ribbon_shell = s_idx;
                let mut fa_out = new_face_a.clone();
                let fa_extra = unseam_nurbs_face(&mut sink, &mut fa_out, tolerance);
                faces_out.push(fa_out);
                faces_out.extend(fa_extra);
            } else if f.id == face_b.id {
                let mut fb_out = new_face_b.clone();
                let fb_extra = unseam_nurbs_face(&mut sink, &mut fb_out, tolerance);
                faces_out.push(fb_out);
                faces_out.extend(fb_extra);
            } else {
                let mut f_cloned = f.clone();
                if !open_end_arcs.is_empty() {
                    let end_arcs = &open_end_arcs;
                    // Replace old unsplit transverse boundary edges (from face_a / face_b) that
                    // were shortened by `relimit_face` so end-cap loops terminate at `arc.pa`/`arc.pb`.
                    let rebuilt_edge_map: BTreeMap<u64, (EntityId, bool)> = {
                        let mut map = BTreeMap::new();
                        for orig_e in &body.edges {
                            if orig_e.id == edge_id {
                                continue;
                            }
                            let touches_end = end_arcs
                                .iter()
                                .map(|a| a.old_vertex)
                                .find(|ev| orig_e.vertices.contains(ev));
                            let Some(retired_v) = touches_end else {
                                continue;
                            };
                            let kept_v = if orig_e.vertices[0] == retired_v {
                                orig_e.vertices[1]
                            } else {
                                orig_e.vertices[0]
                            };
                            let Some(orig_curve) = body.curve(orig_e.curve) else {
                                continue;
                            };
                            let orig_mid = orig_curve.point_at(0.5);
                            let mut best_cand: Option<(f64, EntityId, bool)> = None;
                            for candidate in new_face_a
                                .loops
                                .iter()
                                .chain(new_face_b.loops.iter())
                                .flat_map(|l| &l.coedges)
                                .map(|c| c.edge)
                            {
                                if candidate.value() < first_new_id {
                                    continue;
                                }
                                if let Some(ce) = sink.edges.iter().find(|e| e.id == candidate)
                                    && ce.vertices.contains(&kept_v)
                                    && let Some(new_other) = ce
                                        .vertices
                                        .iter()
                                        .find(|&&v| v != kept_v)
                                        .and_then(|&v| sink.point_of(v))
                                    && end_arcs.iter().any(|a| {
                                        new_other.distance(a.pa) <= tolerance.linear * 32.0
                                            || new_other.distance(a.pb) <= tolerance.linear * 32.0
                                    })
                                    && let Some(cc) = sink.curves.get(ce.curve.0)
                                {
                                    let score = point_distance_to_curve(orig_curve, new_other)
                                        + cc.point_at(0.5).distance(orig_mid);
                                    let same_dir = (orig_e.vertices[0] == kept_v
                                        && ce.vertices[0] == kept_v)
                                        || (orig_e.vertices[1] == kept_v
                                            && ce.vertices[1] == kept_v);
                                    if best_cand.is_none_or(|(bd, _, _)| score < bd) {
                                        best_cand = Some((score, ce.id, !same_dir));
                                    }
                                }
                            }
                            if let Some((_, cid, flipped)) = best_cand {
                                map.insert(orig_e.id.value(), (cid, flipped));
                            }
                        }
                        map
                    };
                    if !rebuilt_edge_map.is_empty() {
                        for l in &mut f_cloned.loops {
                            for c in &mut l.coedges {
                                if let Some(&(new_id, flipped)) =
                                    rebuilt_edge_map.get(&c.edge.value())
                                {
                                    c.edge = new_id;
                                    if flipped {
                                        c.sense = c.sense.flipped();
                                    }
                                    c.pcurve = None;
                                }
                            }
                        }
                    }
                    for arc in end_arcs {
                        let Some(old_pt) = body.vertex(arc.old_vertex).map(|v| v.point) else {
                            continue;
                        };
                        let _ = old_pt;
                        for l in &mut f_cloned.loops {
                            let mut patched = Vec::with_capacity(l.coedges.len() + 1);
                            let n_c = l.coedges.len();
                            for ci in 0..n_c {
                                let c = &l.coedges[ci];
                                patched.push(c.clone());
                                let next_c = &l.coedges[(ci + 1) % n_c];
                                let c_end = sink.edges.iter().find(|e| e.id == c.edge).map(|e| {
                                    if c.sense == Sense::Forward {
                                        e.vertices[1]
                                    } else {
                                        e.vertices[0]
                                    }
                                });
                                let next_start =
                                    sink.edges.iter().find(|e| e.id == next_c.edge).map(|e| {
                                        if next_c.sense == Sense::Forward {
                                            e.vertices[0]
                                        } else {
                                            e.vertices[1]
                                        }
                                    });
                                if let (Some(ce), Some(ns)) = (c_end, next_start)
                                    && ce != ns
                                {
                                    let p_ce =
                                        sink.vertices.iter().find(|v| v.id == ce).map(|v| v.point);
                                    let p_ns =
                                        sink.vertices.iter().find(|v| v.id == ns).map(|v| v.point);
                                    if let (Some(p0), Some(p1)) = (p_ce, p_ns) {
                                        if p0.distance(arc.pa) <= tolerance.linear * 16.0
                                            && p1.distance(arc.pb) <= tolerance.linear * 16.0
                                        {
                                            patched.push(Coedge {
                                                edge: arc.arc_edge,
                                                sense: Sense::Forward,
                                                pcurve: None,
                                            });
                                        } else if p0.distance(arc.pb) <= tolerance.linear * 16.0
                                            && p1.distance(arc.pa) <= tolerance.linear * 16.0
                                        {
                                            patched.push(Coedge {
                                                edge: arc.arc_edge,
                                                sense: Sense::Reversed,
                                                pcurve: None,
                                            });
                                        }
                                    }
                                }
                            }
                            l.coedges = patched;
                        }
                    }
                }
                for &(old_e, pair, bot_flipped) in &split_bot_pairs {
                    for l in &mut f_cloned.loops {
                        let mut nc = Vec::with_capacity(l.coedges.len() + 1);
                        for c in &l.coedges {
                            if c.edge == old_e {
                                let eff_sense = if bot_flipped {
                                    c.sense.flipped()
                                } else {
                                    c.sense
                                };
                                match eff_sense {
                                    Sense::Forward => {
                                        nc.push(Coedge {
                                            edge: pair[0],
                                            sense: Sense::Forward,
                                            pcurve: None,
                                        });
                                        nc.push(Coedge {
                                            edge: pair[1],
                                            sense: Sense::Forward,
                                            pcurve: None,
                                        });
                                    }
                                    Sense::Reversed => {
                                        nc.push(Coedge {
                                            edge: pair[1],
                                            sense: Sense::Reversed,
                                            pcurve: None,
                                        });
                                        nc.push(Coedge {
                                            edge: pair[0],
                                            sense: Sense::Reversed,
                                            pcurve: None,
                                        });
                                    }
                                }
                            } else {
                                nc.push(c.clone());
                            }
                        }
                        l.coedges = nc;
                    }
                }
                for (old_e, c0, c1) in &split_trans_pairs {
                    for l in &mut f_cloned.loops {
                        let mut nc = Vec::with_capacity(l.coedges.len() + 1);
                        for c in &l.coedges {
                            if c.edge == *old_e {
                                match c.sense {
                                    Sense::Forward => {
                                        nc.push(c0.clone());
                                        nc.push(c1.clone());
                                    }
                                    Sense::Reversed => {
                                        let mut r1 = c1.clone();
                                        r1.sense = r1.sense.flipped();
                                        let mut r0 = c0.clone();
                                        r0.sense = r0.sense.flipped();
                                        nc.push(r1);
                                        nc.push(r0);
                                    }
                                }
                            } else {
                                nc.push(c.clone());
                            }
                        }
                        l.coedges = nc;
                    }
                }
                ensure_face_pcurves(&sink, &mut f_cloned, tolerance);
                faces_out.push(f_cloned);
            }
        }
        occupants.push(faces_out);
    }
    if let Some(shell) = occupants.get_mut(ribbon_shell) {
        shell.extend(extra_faces);
    }

    let mut gone: Vec<EntityId> = Vec::new();
    let live: BTreeSet<u64> = occupants
        .iter()
        .flatten()
        .flat_map(|f| f.loops.iter())
        .flat_map(|l| l.coedges.iter())
        .map(|c| c.edge.value())
        .collect();
    sink.edges.retain(|e| {
        if live.contains(&e.id.value()) {
            true
        } else {
            gone.push(e.id);
            false
        }
    });
    let live_v: BTreeSet<u64> = sink
        .edges
        .iter()
        .flat_map(|e| e.vertices.into_iter())
        .map(|v| v.value())
        .collect();
    sink.vertices.retain(|v| live_v.contains(&v.id.value()));
    let mut journal = sink.builder.take_journal().unwrap_or_default();
    journal.deleted(edge_id);
    for &(old_e, pair, _) in &split_bot_pairs {
        journal.split(old_e, vec![pair[0], pair[1]]);
    }
    for (old_e, c0, c1) in &split_trans_pairs {
        journal.split(*old_e, vec![c0.edge, c1.edge]);
    }
    for e in gone {
        if split_bot_pairs.iter().any(|&(old_e, _, _)| e == old_e)
            || split_trans_pairs.iter().any(|(old_e, _, _)| e == *old_e)
        {
            continue;
        }
        journal.deleted(e);
    }
    let body_id = sink.builder.id();
    let mut out = Body {
        id: body_id,
        kind: BodyKind::Solid,
        sweep: None,
        shells: occupants.into_iter().map(|faces| Shell { faces }).collect(),
        edges: sink.edges,
        vertices: sink.vertices,
        surfaces: sink.surfaces,
        curves: sink.curves,
        tolerance,
    };
    wind_outward(&mut out);
    crate::pcurve::fill_pcurves(&mut out);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(BlendResult { body: out, journal })
}

// ---------------------------------------------------------------------------------------------
// Multi-ribbon variable-radius & chordal-width blending (chains, disjoint selections, corners)
// ---------------------------------------------------------------------------------------------

/// Validate `edges` are non-empty, present in `body`, and deduplicated in original order.
fn validate_unique_edges(body: &Body, edges: &[EntityId]) -> Result<Vec<EntityId>, KernelError> {
    if edges.is_empty() {
        return Err(KernelError::Degenerate {
            what: "a blend names no edge",
        });
    }
    let mut unique = Vec::with_capacity(edges.len());
    for &eid in edges {
        if body.edge(eid).is_none() {
            return Err(KernelError::Degenerate {
                what: "the blend names an edge this body does not have",
            });
        }
        if !unique.contains(&eid) {
            unique.push(eid);
        }
    }
    Ok(unique)
}

/// Append all changes of `src` onto `dst`.
fn compose_blend_journal(dst: &mut TopologyJournal, src: &TopologyJournal) {
    for change in src.changes() {
        match change {
            TopologyChange::Created { id } => dst.created(*id),
            TopologyChange::Split { from, into } => dst.split(*from, into.clone()),
            TopologyChange::Merged { from, into } => dst.merged(from.clone(), *into),
            TopologyChange::Deleted { id } => dst.deleted(*id),
        }
    }
}

/// Evaluate a constant chordal-width equivalent fillet radius if `edge_id` has uniform
/// dihedral angle between two analytic faces (`Plane-Plane` straight line or `Plane-Cylinder` rim).
fn constant_chordal_radius_for_edge(
    body: &Body,
    index: &BodyIndex,
    edge_id: EntityId,
    chord_width: f64,
    tolerance: Tolerance,
) -> Option<f64> {
    use crate::surface_eval::SurfaceEval;
    let edge = body.edge(edge_id)?;
    let curve = body.curve(edge.curve)?;
    let faces = index.faces_of_edge(edge_id);
    if faces.len() != 2 || faces[0] == faces[1] {
        return None;
    }
    let fa = find_face(body, faces[0])?;
    let fb = find_face(body, faces[1])?;
    let sa = body.surface(fa.surface)?;
    let sb = body.surface(fb.surface)?;
    let compatible = match curve {
        CurveDef::Line { .. } => {
            matches!(sa, SurfaceDef::Plane { .. }) && matches!(sb, SurfaceDef::Plane { .. })
        }
        CurveDef::Circle { normal, .. } => {
            let perp = |s_p: &SurfaceDef, s_c: &SurfaceDef| -> bool {
                if let (SurfaceDef::Plane { normal: np, .. }, SurfaceDef::Cylinder { axis, .. }) =
                    (s_p, s_c)
                    && let (Some(nu), Some(au), Some(cn)) =
                        (np.normalized(), axis.normalized(), normal.normalized())
                {
                    return nu.cross(au).length() <= 1e-6 && nu.cross(cn).length() <= 1e-6;
                }
                false
            };
            perp(sa, sb) || perp(sb, sa)
        }
        _ => false,
    };
    if !compatible {
        return None;
    }
    let sample_r = |t: f64| -> Option<f64> {
        let p = curve.point_at(t);
        let pa = sa.closest_point(p, fa.domain, tolerance.linear)?;
        let pb = sb.closest_point(p, fb.domain, tolerance.linear)?;
        let na = outward_normal_at(sa, fa.sense, pa.u, pa.v)?;
        let nb = outward_normal_at(sb, fb.sense, pb.u, pb.v)?;
        let sin_half = (0.5 * (1.0 - na.dot(nb))).max(1e-6).sqrt();
        Some(chord_width / (2.0 * sin_half))
    };
    let r0 = sample_r(0.1)?;
    let r_mid = sample_r(0.5)?;
    let r1 = sample_r(0.9)?;
    let tol = tolerance.linear * 32.0;
    if (r0 - r_mid).abs() <= tol && (r1 - r_mid).abs() <= tol {
        Some(r_mid)
    } else {
        None
    }
}

/// If all selected edges evaluate to one uniform constant radius within `tolerance`, return `Some(r)`.
fn uniform_constant_radius(
    body: &Body,
    edges: &[EntityId],
    law: &RadiusLaw,
    chord_width: Option<f64>,
    tolerance: Tolerance,
) -> Option<f64> {
    if let Some(w) = chord_width {
        let index = body.index();
        let mut first_r: Option<f64> = None;
        for &eid in edges {
            let r = constant_chordal_radius_for_edge(body, &index, eid, w, tolerance)?;
            if let Some(r0) = first_r {
                if (r - r0).abs() > tolerance.linear * 32.0 {
                    return None;
                }
            } else {
                first_r = Some(r);
            }
        }
        return first_r;
    }
    if let RadiusLaw::Constant(r) = *law {
        return Some(r);
    }
    None
}

/// Partition `edges` into vertex-connected components, preserving deterministic input order.
fn edge_connected_components(body: &Body, edges: &[EntityId]) -> Vec<Vec<EntityId>> {
    let n = edges.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut by_vertex: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for (idx, &eid) in edges.iter().enumerate() {
        if let Some(edge) = body.edge(eid) {
            for v in edge.vertices {
                by_vertex.entry(v.value()).or_default().push(idx);
            }
        }
    }
    for group in by_vertex.into_values() {
        for &a in &group {
            for &b in &group {
                if a != b && !adj[a].contains(&b) {
                    adj[a].push(b);
                }
            }
        }
    }
    let mut visited = vec![false; n];
    let mut components = Vec::new();
    for start in 0..n {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        let mut queue = vec![start];
        let mut head = 0usize;
        let mut comp_indices = Vec::new();
        while head < queue.len() {
            let cur = queue[head];
            head += 1;
            comp_indices.push(cur);
            for &nxt in &adj[cur] {
                if !visited[nxt] {
                    visited[nxt] = true;
                    queue.push(nxt);
                }
            }
        }
        comp_indices.sort_unstable();
        components.push(comp_indices.into_iter().map(|i| edges[i]).collect());
    }
    components
}

#[derive(Clone, Copy)]
struct EdgeGeomKey {
    p0: Point3,
    pm: Point3,
    p1: Point3,
    closed: bool,
    circle: Option<(Point3, Vector3, f64)>,
}

fn edge_geom_key(body: &Body, eid: EntityId) -> Option<EdgeGeomKey> {
    let e = body.edge(eid)?;
    let c = body.curve(e.curve)?;
    let p0 = body
        .vertex(e.vertices[0])
        .map_or_else(|| c.point_at(0.0), |v| v.point);
    let p1 = body
        .vertex(e.vertices[1])
        .map_or_else(|| c.point_at(1.0), |v| v.point);
    let pm = c.point_at(0.5);
    let circle = match c {
        CurveDef::Circle {
            centre,
            normal,
            radius,
            ..
        } => normal.normalized().map(|n| (*centre, n, *radius)),
        _ => None,
    };
    Some(EdgeGeomKey {
        p0,
        pm,
        p1,
        closed: e.vertices[0] == e.vertices[1],
        circle,
    })
}

fn point_on_segment(p: Point3, a: Point3, b: Point3, slack: f64) -> bool {
    let ab = b - a;
    let len2 = ab.dot(ab);
    if len2 <= slack * slack {
        return p.distance(a) <= slack;
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    let proj = a + ab * t;
    p.distance(proj) <= slack
}

fn score_edge_match(body: &Body, cand: EntityId, key: EdgeGeomKey, slack: f64) -> Option<f64> {
    let ck = edge_geom_key(body, cand)?;
    if ck.closed != key.closed {
        return None;
    }
    if key.closed {
        let d = ck.pm.distance(key.pm) + ck.p0.distance(key.p0);
        if d <= slack * 4.0 { Some(d) } else { None }
    } else {
        let direct = ck.p0.distance(key.p0) + ck.p1.distance(key.p1) + ck.pm.distance(key.pm);
        let reversed = ck.p0.distance(key.p1) + ck.p1.distance(key.p0) + ck.pm.distance(key.pm);
        let best_end = direct.min(reversed);
        if best_end <= slack {
            return Some(best_end);
        }
        if point_on_segment(ck.p0, key.p0, key.p1, slack)
            && point_on_segment(ck.p1, key.p0, key.p1, slack)
            && point_on_segment(ck.pm, key.p0, key.p1, slack)
        {
            return Some(ck.pm.distance(key.pm));
        }
        None
    }
}

fn is_circle_subarc(body: &Body, cand: EntityId, key: EdgeGeomKey, slack: f64) -> bool {
    let Some((c_orig, n_orig, r_orig)) = key.circle else {
        return false;
    };
    let Some(ck) = edge_geom_key(body, cand) else {
        return false;
    };
    if ck.closed {
        return false;
    }
    if let Some((c_cand, n_cand, r_cand)) = ck.circle {
        return c_cand.distance(c_orig) <= slack
            && (r_cand - r_orig).abs() <= slack
            && n_cand.cross(n_orig).length() <= 1e-3;
    }
    [ck.p0, ck.pm, ck.p1].iter().all(|p| {
        let d = *p - c_orig;
        (d.length() - r_orig).abs() <= slack && d.dot(n_orig).abs() <= slack
    })
}

fn relocate_edges(
    tracker: &crate::cell_tracker::CellTracker,
    body: &Body,
    orig_id: EntityId,
    key: EdgeGeomKey,
    tolerance: Tolerance,
) -> Vec<EntityId> {
    let slack = (tolerance.linear * 128.0).max(1e-5);
    if key.closed {
        let tracked_arcs: Vec<EntityId> = tracker
            .equivalent_cells(orig_id)
            .into_iter()
            .filter(|&cid| body.edge(cid).is_some() && is_circle_subarc(body, cid, key, slack))
            .collect();
        if tracked_arcs.len() >= 2 {
            return tracked_arcs;
        }
    }
    let tracked: Vec<(f64, EntityId)> = tracker
        .equivalent_cells(orig_id)
        .into_iter()
        .filter_map(|cid| score_edge_match(body, cid, key, slack).map(|s| (s, cid)))
        .collect();
    if let Some((_, best)) = tracked.iter().min_by(|a, b| a.0.total_cmp(&b.0)) {
        return vec![*best];
    }
    if let Some((_, best)) = body
        .edges
        .iter()
        .filter_map(|e| score_edge_match(body, e.id, key, slack).map(|s| (s, e.id)))
        .min_by(|a, b| a.0.total_cmp(&b.0))
    {
        return vec![best];
    }
    if key.closed {
        let arcs: Vec<EntityId> = body
            .edges
            .iter()
            .filter(|e| is_circle_subarc(body, e.id, key, slack))
            .map(|e| e.id)
            .collect();
        if arcs.len() >= 2 {
            return arcs;
        }
    }
    Vec::new()
}

/// Multi-edge variable-radius and chordal-width fillet dispatcher.
fn multi_ribbon_blend(
    body: &Body,
    edges: &[EntityId],
    law: &RadiusLaw,
    chord_width: Option<f64>,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    multi_ribbon_blend_with_continuity(
        body,
        edges,
        law,
        chord_width,
        BlendContinuity::G1Circular,
        tolerance,
    )
}

fn multi_ribbon_blend_with_continuity(
    body: &Body,
    edges: &[EntityId],
    law: &RadiusLaw,
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    if continuity == BlendContinuity::G1Circular
        && let Some(const_r) = uniform_constant_radius(body, edges, law, chord_width, tolerance)
    {
        let index = body.index();
        let all_analytic = edges.iter().all(|&id| {
            let faces = index.faces_of_edge(id);
            let is_line = body
                .edge(id)
                .and_then(|e| body.curve(e.curve))
                .is_some_and(|c| matches!(c, CurveDef::Line { .. }));
            let is_circ = body
                .edge(id)
                .and_then(|e| body.curve(e.curve))
                .is_some_and(|c| matches!(c, CurveDef::Circle { .. } | CurveDef::Ellipse { .. }));
            faces.len() == 2 && {
                let s0 = find_face(body, faces[0]).and_then(|f| body.surface(f.surface));
                let s1 = find_face(body, faces[1]).and_then(|f| body.surface(f.surface));
                (is_line
                    && matches!(
                        (s0, s1),
                        (
                            Some(SurfaceDef::Plane { .. }),
                            Some(SurfaceDef::Plane { .. })
                        )
                    ))
                    || (is_circ
                        && matches!(
                            (s0, s1),
                            (
                                Some(SurfaceDef::Plane { .. }),
                                Some(SurfaceDef::Cylinder { .. } | SurfaceDef::Sphere { .. })
                            ) | (
                                Some(SurfaceDef::Cylinder { .. } | SurfaceDef::Sphere { .. }),
                                Some(SurfaceDef::Plane { .. })
                            )
                        ))
            }
        });
        if all_analytic && let Ok(res) = blend(body, edges, Shape::Fillet(const_r), tolerance) {
            return Ok(res);
        }
    }

    multi_ribbon_components_with_continuity(body, edges, law, chord_width, continuity, tolerance)
}

fn multi_ribbon_components_with_continuity(
    body: &Body,
    edges: &[EntityId],
    law: &RadiusLaw,
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let components = edge_connected_components(body, edges);
    let mut comp_keys: Vec<Vec<(EntityId, EdgeGeomKey)>> = Vec::with_capacity(components.len());
    for comp in &components {
        let mut keys = Vec::with_capacity(comp.len());
        for &eid in comp {
            let key = edge_geom_key(body, eid).ok_or(KernelError::Degenerate {
                what: "the blend names an edge this body does not have",
            })?;
            keys.push((eid, key));
        }
        comp_keys.push(keys);
    }

    let mut current = body.clone();
    let mut tracker = crate::cell_tracker::CellTracker::new();
    let mut total_journal = TopologyJournal::default();

    for group in &comp_keys {
        let mut target_edges = Vec::with_capacity(group.len());
        for &(orig_eid, geom_key) in group {
            let live_ids = relocate_edges(&tracker, &current, orig_eid, geom_key, tolerance);
            if live_ids.is_empty() {
                return Err(refuse(format!(
                    "previously blended geometry absorbed or consumed Edge({})",
                    orig_eid.value()
                )));
            }
            for lid in live_ids {
                if !target_edges.contains(&lid) {
                    target_edges.push(lid);
                }
            }
        }
        let step = if target_edges.len() == 1 {
            blend_single_variable_edge_with_continuity(
                &current,
                target_edges[0],
                law,
                chord_width,
                continuity,
                tolerance,
            )?
        } else {
            blend_connected_variable_component_with_continuity(
                &current,
                &target_edges,
                law,
                chord_width,
                continuity,
                tolerance,
            )?
        };
        tracker.push_journal_with_bodies(&step.journal, &current, &step.body);
        compose_blend_journal(&mut total_journal, &step.journal);
        current = step.body;
    }

    Ok(BlendResult {
        body: current,
        journal: total_journal,
    })
}

fn blend_single_variable_edge_with_continuity(
    body: &Body,
    edge_id: EntityId,
    law: &RadiusLaw,
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    match rolling_ball_nurbs_blend_law_with_continuity(
        body,
        edge_id,
        law,
        chord_width,
        continuity,
        tolerance,
    ) {
        Ok(res) => Ok(res),
        Err(err) => {
            if continuity == BlendContinuity::G1Circular
                && chord_width.is_none()
                && let RadiusLaw::Linear { start, end } = *law
                && let Some(edge) = body.edge(edge_id)
                && matches!(body.curve(edge.curve), Some(CurveDef::Line { .. }))
            {
                let res = crate::fillet_variable::fillet_edge_variable(
                    body, edge_id, start, end, tolerance,
                )?;
                return Ok(BlendResult {
                    body: res.body,
                    journal: res.journal,
                });
            }
            Err(err)
        }
    }
}

#[derive(Clone)]
struct SegmentedLaw<'a> {
    base: &'a RadiusLaw,
    s0: f64,
    s1: f64,
    forward: bool,
}

impl<'a> SegmentedLaw<'a> {
    fn to_radius_law(&self) -> RadiusLaw {
        let mut samples = Vec::with_capacity(17);
        for i in 0..=16 {
            let t = i as f64 / 16.0;
            let u = if self.forward { t } else { 1.0 - t };
            let s = self.s0 + (self.s1 - self.s0) * u;
            samples.push((t, self.base.eval(s)));
        }
        RadiusLaw::Table(samples)
    }
}

fn edge_length(body: &Body, edge_id: EntityId) -> f64 {
    let Some(e) = body.edge(edge_id) else {
        return 0.0;
    };
    let Some(c) = body.curve(e.curve) else {
        return 0.0;
    };
    let mut len = 0.0;
    let mut prev = c.point_at(0.0);
    for i in 1..=16 {
        let pt = c.point_at(i as f64 / 16.0);
        len += prev.distance(pt);
        prev = pt;
    }
    len.max(1e-6)
}

fn edge_tangent_at(body: &Body, edge_id: EntityId, at_start: bool) -> Option<Vector3> {
    let e = body.edge(edge_id)?;
    if e.vertices[0] != e.vertices[1] {
        let v = if at_start {
            e.vertices[0]
        } else {
            e.vertices[1]
        };
        let t = tangent_away(body, edge_id, v)?;
        return Some(if at_start { t } else { t * -1.0 });
    }
    let c = body.curve(e.curve)?;
    if at_start {
        (c.point_at(1e-3) - c.point_at(0.0)).normalized()
    } else {
        (c.point_at(1.0) - c.point_at(1.0 - 1e-3)).normalized()
    }
}

struct RibbonSolved {
    edge_id: EntityId,
    face_a: Face,
    face_b: Face,
    surf_a: SurfaceDef,
    surf_b: SurfaceDef,
    n_a_mid: Vector3,
    n_b_mid: Vector3,
    convex: bool,
    closed: bool,
    p_mid: Point3,
    centers: Vec<Point3>,
    qa_pts: Vec<Point3>,
    qb_pts: Vec<Point3>,
    radii: Vec<f64>,
    ctrl_a: Vec<Point3>,
    ctrl_b: Vec<Point3>,
    ctrl_mid: Vec<Point3>,
    w_mid: Vec<f64>,
    rail_a_curve: CurveDef,
    rail_b_curve: CurveDef,
    ribbon_nurbs: NurbsSurface,
    g2_sections: Option<Vec<[Point3; 6]>>,
}

fn solve_ribbon_data(
    body: &Body,
    edge_id: EntityId,
    law: &RadiusLaw,
    chord_width: Option<f64>,
    tolerance: Tolerance,
) -> Result<RibbonSolved, KernelError> {
    solve_ribbon_data_with_continuity(
        body,
        edge_id,
        law,
        chord_width,
        BlendContinuity::G1Circular,
        tolerance,
    )
}

fn solve_ribbon_data_with_continuity(
    body: &Body,
    edge_id: EntityId,
    law: &RadiusLaw,
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<RibbonSolved, KernelError> {
    use crate::surface_eval::SurfaceEval;
    let radius = law.representative();
    let index = body.index();
    let edge = body.edge(edge_id).ok_or(KernelError::Degenerate {
        what: "the blend names an edge this body does not have",
    })?;
    let curve = body
        .curve(edge.curve)
        .ok_or_else(|| refuse(format!("Edge({}) states no curve", edge_id.value())))?
        .clone();
    let faces = index.faces_of_edge(edge_id);
    if faces.len() != 2 {
        return Err(refuse(format!(
            "Edge({}) is bounded by {} faces, expected 2 for a solid blend",
            edge_id.value(),
            faces.len()
        )));
    }
    let face_a = find_face(body, faces[0])
        .ok_or(KernelError::Degenerate {
            what: "edge references missing face",
        })?
        .clone();
    let face_b = find_face(body, faces[1])
        .ok_or(KernelError::Degenerate {
            what: "edge references missing face",
        })?
        .clone();
    let surf_a = body
        .surface(face_a.surface)
        .ok_or(KernelError::Degenerate {
            what: "face states no surface",
        })?
        .clone();
    let surf_b = body
        .surface(face_b.surface)
        .ok_or(KernelError::Degenerate {
            what: "face states no surface",
        })?
        .clone();
    let (face_a, face_b, surf_a, surf_b) = if matches!(surf_a, SurfaceDef::Plane { .. })
        && !matches!(surf_b, SurfaceDef::Plane { .. })
    {
        (face_b, face_a, surf_b, surf_a)
    } else {
        (face_a, face_b, surf_a, surf_b)
    };
    let closed = edge.vertices[0] == edge.vertices[1]
        || curve.point_at(0.0).distance(curve.point_at(1.0)) <= tolerance.linear * 16.0;
    let p_mid = curve.point_at(0.5);
    let t_mid = (curve.point_at(0.501) - curve.point_at(0.499))
        .normalized()
        .ok_or_else(|| refuse(format!("Edge({}) has degenerate tangent", edge_id.value())))?;
    let proj_a_mid = surf_a
        .closest_point(p_mid, face_a.domain, tolerance.linear)
        .ok_or_else(|| refuse("Edge midpoint projection failed on face_a"))?;
    let proj_b_mid = surf_b
        .closest_point(p_mid, face_b.domain, tolerance.linear)
        .ok_or_else(|| refuse("Edge midpoint projection failed on face_b"))?;
    let n_a_mid = outward_normal_at(&surf_a, face_a.sense, proj_a_mid.u, proj_a_mid.v)
        .ok_or_else(|| refuse("degenerate normal on face_a"))?;
    let n_b_mid = outward_normal_at(&surf_b, face_b.sense, proj_b_mid.u, proj_b_mid.v)
        .ok_or_else(|| refuse("degenerate normal on face_b"))?;
    let perp_a = n_a_mid
        .cross(t_mid)
        .normalized()
        .ok_or_else(|| refuse("edge tangent parallel to face_a normal"))?;
    let step = (radius * 0.05).max(tolerance.linear * 64.0);
    let in_pos = point_inside_face_uv(
        body,
        &face_a,
        &surf_a,
        p_mid + perp_a * step,
        step,
        tolerance,
    );
    let in_neg = point_inside_face_uv(
        body,
        &face_a,
        &surf_a,
        p_mid + perp_a * (-step),
        step,
        tolerance,
    );
    let inward_a = match (in_pos, in_neg) {
        (true, false) => perp_a,
        (false, true) => perp_a * -1.0,
        _ => {
            if perp_a.dot(n_b_mid) < 0.0 {
                perp_a
            } else {
                perp_a * -1.0
            }
        }
    };
    let convex = inward_a.dot(n_b_mid) < 0.0;
    let sign = if convex { -1.0 } else { 1.0 };

    let n_samples = adaptive_spine_samples(|t| curve.point_at(t), Some(law), closed, tolerance);
    let mut centers = Vec::with_capacity(n_samples + 1);
    let mut qa_pts = Vec::with_capacity(n_samples + 1);
    let mut qb_pts = Vec::with_capacity(n_samples + 1);
    let mut radii = Vec::with_capacity(n_samples + 1);
    let mut prev_c: Option<Point3> = None;

    for k in 0..=n_samples {
        let t = k as f64 / n_samples as f64;
        let pk = curve.point_at(t);
        let h = 1e-4;
        let tk = if closed {
            let tm = if t - h < 0.0 { t - h + 1.0 } else { t - h };
            let tp = if t + h > 1.0 { t + h - 1.0 } else { t + h };
            (curve.point_at(tp) - curve.point_at(tm)).normalized()
        } else {
            (curve.point_at((t + h).min(1.0)) - curve.point_at((t - h).max(0.0))).normalized()
        }
        .ok_or_else(|| {
            refuse(format!(
                "Edge({}) has degenerate tangent at t={t:.3}",
                edge_id.value()
            ))
        })?;

        let solve_station = |r_k: f64,
                             c_hint: Option<Point3>|
         -> Result<(Point3, Point3, Point3), KernelError> {
            let mut c = if let Some(pc) = c_hint {
                pc
            } else {
                let pa0 = surf_a
                    .closest_point(pk, None, tolerance.linear)
                    .ok_or_else(|| refuse("closest_point failed on face_a"))?;
                let pb0 = surf_b
                    .closest_point(pk, None, tolerance.linear)
                    .ok_or_else(|| refuse("closest_point failed on face_b"))?;
                let na0 = outward_normal_at(&surf_a, face_a.sense, pa0.u, pa0.v).unwrap_or(n_a_mid);
                let nb0 = outward_normal_at(&surf_b, face_b.sense, pb0.u, pb0.v).unwrap_or(n_b_mid);
                solve3([
                    [na0.x, na0.y, na0.z, na0.dot(Vector3::from(pk)) + sign * r_k],
                    [nb0.x, nb0.y, nb0.z, nb0.dot(Vector3::from(pk)) + sign * r_k],
                    [tk.x, tk.y, tk.z, tk.dot(Vector3::from(pk))],
                ])
                .ok_or_else(|| refuse("singular rolling-ball station"))?
            };
            let mut qa = pk;
            let mut qb = pk;
            let mut converged = false;
            for _ in 0..24 {
                let pa = surf_a
                    .closest_point(c, None, tolerance.linear * 0.01)
                    .ok_or_else(|| refuse("closest_point failed during Newton on face_a"))?;
                let pb = surf_b
                    .closest_point(c, None, tolerance.linear * 0.01)
                    .ok_or_else(|| refuse("closest_point failed during Newton on face_b"))?;
                let na = outward_normal_at(&surf_a, face_a.sense, pa.u, pa.v)
                    .ok_or_else(|| refuse("degenerate normal on face_a"))?;
                let nb = outward_normal_at(&surf_b, face_b.sense, pb.u, pb.v)
                    .ok_or_else(|| refuse("degenerate normal on face_b"))?;
                qa = pa.point;
                qb = pb.point;
                let f0 = (c - qa).dot(na) - sign * r_k;
                let f1 = (c - qb).dot(nb) - sign * r_k;
                let f2 = (c - pk).dot(tk);
                let err = f0.abs().max(f1.abs()).max(f2.abs());
                if err <= tolerance.linear * 1e-2 {
                    converged = true;
                    break;
                }
                let Some(dc) = solve3([
                    [na.x, na.y, na.z, -f0],
                    [nb.x, nb.y, nb.z, -f1],
                    [tk.x, tk.y, tk.z, -f2],
                ]) else {
                    break;
                };
                let delta = Vector3::from(dc);
                let mut alpha = 1.0;
                let mut accepted = false;
                for _ in 0..5 {
                    let cand = c + delta * alpha;
                    if let (Some(pa2), Some(pb2)) = (
                        surf_a.closest_point(cand, None, tolerance.linear * 0.01),
                        surf_b.closest_point(cand, None, tolerance.linear * 0.01),
                    ) {
                        let na2 =
                            outward_normal_at(&surf_a, face_a.sense, pa2.u, pa2.v).unwrap_or(na);
                        let nb2 =
                            outward_normal_at(&surf_b, face_b.sense, pb2.u, pb2.v).unwrap_or(nb);
                        let e2 = ((cand - pa2.point).dot(na2) - sign * r_k)
                            .abs()
                            .max(((cand - pb2.point).dot(nb2) - sign * r_k).abs())
                            .max((cand - pk).dot(tk).abs());
                        if e2 < err {
                            c = cand;
                            accepted = true;
                            break;
                        }
                    }
                    alpha *= 0.5;
                }
                if !accepted {
                    c = c + delta * 0.25;
                }
            }
            if !converged {
                return Err(refuse(format!(
                    "rolling-ball radius {r_k} failed to converge along Edge({}) at t={t:.3}",
                    edge_id.value()
                )));
            }
            Ok((c, qa, qb))
        };

        let c_hint = prev_c.map(|pc| pc + (pk - curve.point_at((k - 1) as f64 / n_samples as f64)));
        let (r_k, (c, qa, qb)) = if let Some(w) = chord_width {
            let pa0 = surf_a
                .closest_point(pk, None, tolerance.linear)
                .ok_or_else(|| refuse("closest_point failed on face_a"))?;
            let pb0 = surf_b
                .closest_point(pk, None, tolerance.linear)
                .ok_or_else(|| refuse("closest_point failed on face_b"))?;
            let na0 = outward_normal_at(&surf_a, face_a.sense, pa0.u, pa0.v).unwrap_or(n_a_mid);
            let nb0 = outward_normal_at(&surf_b, face_b.sense, pb0.u, pb0.v).unwrap_or(n_b_mid);
            let sin_half = (0.5 * (1.0 - na0.dot(nb0))).max(1e-6).sqrt();
            let mut r0 = w / (2.0 * sin_half);
            let mut sol0 = solve_station(r0, c_hint)?;
            let mut g0 = sol0.1.distance(sol0.2) - w;
            let mut r_final = r0;
            if g0.abs() > tolerance.linear * 1e-2 {
                let mut r1 = r0 * 1.02;
                let mut sol1 = solve_station(r1, Some(sol0.0))?;
                let mut g1 = sol1.1.distance(sol1.2) - w;
                r_final = r1;
                for _ in 0..16 {
                    if g1.abs() <= tolerance.linear * 1e-2 || (g1 - g0).abs() <= 1e-14 {
                        sol0 = sol1;
                        r_final = r1;
                        break;
                    }
                    let r_next = (r1 - g1 * (r1 - r0) / (g1 - g0)).max(tolerance.linear * 4.0);
                    r0 = r1;
                    g0 = g1;
                    sol0 = sol1;
                    r1 = r_next;
                    sol1 = solve_station(r1, Some(sol0.0))?;
                    g1 = sol1.1.distance(sol1.2) - w;
                    r_final = r1;
                    if g1.abs() <= tolerance.linear * 1e-2 {
                        sol0 = sol1;
                        break;
                    }
                }
            }
            (r_final, sol0)
        } else {
            let r_k = law.eval(t);
            (r_k, solve_station(r_k, c_hint)?)
        };
        prev_c = Some(c);
        centers.push(c);
        qa_pts.push(qa);
        qb_pts.push(qb);
        radii.push(r_k);
    }

    if closed {
        centers[n_samples] = centers[0];
        qa_pts[n_samples] = qa_pts[0];
        qb_pts[n_samples] = qb_pts[0];
        radii[n_samples] = radii[0];
    }

    build_ribbon_from_samples_with_continuity(
        edge_id, face_a, face_b, surf_a, surf_b, n_a_mid, n_b_mid, convex, closed, p_mid, centers,
        qa_pts, qb_pts, radii, continuity, tolerance,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_ribbon_from_samples_with_continuity(
    edge_id: EntityId,
    face_a: Face,
    face_b: Face,
    surf_a: SurfaceDef,
    surf_b: SurfaceDef,
    n_a_mid: Vector3,
    n_b_mid: Vector3,
    convex: bool,
    closed: bool,
    p_mid: Point3,
    centers: Vec<Point3>,
    qa_pts: Vec<Point3>,
    qb_pts: Vec<Point3>,
    radii: Vec<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<RibbonSolved, KernelError> {
    use crate::surface_eval::SurfaceEval;
    let eval_piecewise = |pts: &[Point3], t: f64| -> Point3 {
        let s = (t.clamp(0.0, 1.0) * (pts.len() - 1) as f64).min((pts.len() - 1) as f64);
        let idx = (s.floor() as usize).min(pts.len() - 2);
        let frac = s - idx as f64;
        Point3::new(
            pts[idx].x + (pts[idx + 1].x - pts[idx].x) * frac,
            pts[idx].y + (pts[idx + 1].y - pts[idx].y) * frac,
            pts[idx].z + (pts[idx + 1].z - pts[idx].z) * frac,
        )
    };
    let n_samples = qa_pts.len() - 1;
    let spans = if closed {
        48usize
    } else {
        n_samples.clamp(8, 32)
    };
    let n_u = spans + 3;
    let knots_u = uniform_cubic_knots(spans);
    let mut ctrl_a = fit_uniform_cubic(
        |t| {
            let p = eval_piecewise(&qa_pts, t);
            surf_a
                .closest_point(p, None, tolerance.linear)
                .map_or(p, |pr| pr.point)
        },
        spans,
    )?;
    let mut ctrl_b = fit_uniform_cubic(
        |t| {
            let p = eval_piecewise(&qb_pts, t);
            surf_b
                .closest_point(p, None, tolerance.linear)
                .map_or(p, |pr| pr.point)
        },
        spans,
    )?;
    let mut ctrl_c = fit_uniform_cubic(|t| eval_piecewise(&centers, t), spans)?;
    if !closed {
        ctrl_a[0] = qa_pts[0];
        ctrl_a[n_u - 1] = qa_pts[n_samples];
        ctrl_b[0] = qb_pts[0];
        ctrl_b[n_u - 1] = qb_pts[n_samples];
        ctrl_c[0] = centers[0];
        ctrl_c[n_u - 1] = centers[n_samples];
    }
    let rail_a_curve = CurveDef::Nurbs(
        cadio_model::NurbsCurve::new(3, ctrl_a.clone(), vec![1.0; n_u], knots_u.clone()).map_err(
            |_| KernelError::Degenerate {
                what: "failed to construct cubic NURBS contact rail A",
            },
        )?,
    );
    let rail_b_curve = CurveDef::Nurbs(
        cadio_model::NurbsCurve::new(3, ctrl_b.clone(), vec![1.0; n_u], knots_u.clone()).map_err(
            |_| KernelError::Degenerate {
                what: "failed to construct cubic NURBS contact rail B",
            },
        )?,
    );
    let mut ctrl_mid = Vec::with_capacity(n_u);
    let mut w_mid = Vec::with_capacity(n_u);
    for i in 0..n_u {
        let r_i = ctrl_a[i].distance(ctrl_c[i]).max(tolerance.linear);
        let d0 = (ctrl_a[i] - ctrl_c[i]).normalized().unwrap_or(n_a_mid);
        let d2 = (ctrl_b[i] - ctrl_c[i]).normalized().unwrap_or(n_b_mid);
        let cos_half = (0.5 * (1.0 + d0.dot(d2))).max(1e-6).sqrt();
        let bisector = (d0 + d2).normalized().unwrap_or(d0);
        ctrl_mid.push(ctrl_c[i] + bisector * (r_i / cos_half));
        w_mid.push(cos_half);
    }
    let (ribbon_nurbs, g2_sections) = match continuity {
        BlendContinuity::G1Circular => {
            let knots_v = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
            let mut control = Vec::with_capacity(n_u);
            let mut weights = Vec::with_capacity(n_u);
            for i in 0..n_u {
                control.push(vec![ctrl_a[i], ctrl_mid[i], ctrl_b[i]]);
                weights.push(vec![1.0, w_mid[i], 1.0]);
            }
            let surf =
                NurbsSurface::new(3, 2, control, weights, knots_u, knots_v).map_err(|_| {
                    KernelError::Degenerate {
                        what: "rolling-ball NURBS ribbon surface construction failed",
                    }
                })?;
            (surf, None)
        }
        BlendContinuity::G2Curvature => {
            let (surf, secs) = build_g2_ribbon_nurbs(
                &surf_a,
                face_a.sense,
                &surf_b,
                face_b.sense,
                &ctrl_a,
                &ctrl_b,
                &ctrl_c,
                n_a_mid,
                n_b_mid,
                knots_u,
                tolerance,
            )?;
            (surf, Some(secs))
        }
    };
    Ok(RibbonSolved {
        edge_id,
        face_a,
        face_b,
        surf_a,
        surf_b,
        n_a_mid,
        n_b_mid,
        convex,
        closed,
        p_mid,
        centers,
        qa_pts,
        qb_pts,
        radii,
        ctrl_a,
        ctrl_b,
        ctrl_mid,
        w_mid,
        rail_a_curve,
        rail_b_curve,
        ribbon_nurbs,
        g2_sections,
    })
}

/// Dispatch a connected component of 2+ selected edges with varying radii.
fn blend_connected_variable_component_with_continuity(
    body: &Body,
    comp_edges: &[EntityId],
    law: &RadiusLaw,
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let mut v_edges: BTreeMap<u64, Vec<EntityId>> = BTreeMap::new();
    for &eid in comp_edges {
        if let Some(edge) = body.edge(eid) {
            for v in edge.vertices {
                let list = v_edges.entry(v.value()).or_default();
                if !list.contains(&eid) {
                    list.push(eid);
                }
            }
        }
    }
    let max_deg = v_edges.values().map(Vec::len).max().unwrap_or(0);
    if max_deg >= 3 {
        return blend_variable_corner_component(
            body,
            comp_edges,
            &v_edges,
            law,
            chord_width,
            tolerance,
        );
    }

    let ordered = order_chain_edges(body, comp_edges, &v_edges)?;
    let lengths: Vec<f64> = ordered
        .iter()
        .map(|&(eid, _)| edge_length(body, eid))
        .collect();
    let total_len: f64 = lengths.iter().sum::<f64>().max(1e-6);
    let mut acc = 0.0;
    let mut laws: Vec<RadiusLaw> = Vec::with_capacity(ordered.len());
    for (i, &(_, fwd)) in ordered.iter().enumerate() {
        let s0 = acc / total_len;
        acc += lengths[i];
        let s1 = acc / total_len;
        laws.push(
            SegmentedLaw {
                base: law,
                s0,
                s1,
                forward: fwd,
            }
            .to_radius_law(),
        );
    }

    if is_chain_tangent(body, &ordered) {
        return blend_tangent_variable_chain_with_continuity(
            body,
            &ordered,
            &laws,
            chord_width,
            continuity,
            tolerance,
        );
    }
    if ordered.len() == 2 {
        return blend_two_edge_miter_variable(body, &ordered, &laws, chord_width, tolerance);
    }
    Err(refuse(
        "variable-radius multi-edge chain has a sharp internal vertex across >2 edges; blend \
         each tangent branch or corner group explicitly",
    ))
}

fn order_chain_edges(
    body: &Body,
    edges: &[EntityId],
    v_edges: &BTreeMap<u64, Vec<EntityId>>,
) -> Result<Vec<(EntityId, bool)>, KernelError> {
    let mut start_vertex = None;
    for (&vid, inc) in v_edges {
        if inc.len() == 1 {
            start_vertex = Some(EntityId::new(vid));
            break;
        }
    }
    let mut used: BTreeSet<u64> = BTreeSet::new();
    let mut ordered = Vec::with_capacity(edges.len());
    let first_edge = if let Some(sv) = start_vertex {
        v_edges[&sv.value()][0]
    } else {
        edges[0]
    };
    let e0 = body.edge(first_edge).ok_or(KernelError::Degenerate {
        what: "chain edge missing",
    })?;
    let mut cur_v = if let Some(sv) = start_vertex {
        sv
    } else {
        e0.vertices[0]
    };
    let mut cur_e = first_edge;
    while used.insert(cur_e.value()) {
        let e = body.edge(cur_e).ok_or(KernelError::Degenerate {
            what: "chain edge missing",
        })?;
        let fwd = e.vertices[0] == cur_v;
        let next_v = if fwd { e.vertices[1] } else { e.vertices[0] };
        ordered.push((cur_e, fwd));
        cur_v = next_v;
        let Some(inc) = v_edges.get(&cur_v.value()) else {
            break;
        };
        let next_e = inc.iter().copied().find(|eid| !used.contains(&eid.value()));
        let Some(ne) = next_e else {
            break;
        };
        cur_e = ne;
    }
    if ordered.len() != edges.len() {
        return Err(refuse("selected chain edges are disconnected or branched"));
    }
    Ok(ordered)
}

fn is_chain_tangent(body: &Body, ordered: &[(EntityId, bool)]) -> bool {
    let pair_tangent = |(e0, fwd0): (EntityId, bool), (e1, fwd1): (EntityId, bool)| -> bool {
        let Some(t0) = edge_tangent_at(body, e0, !fwd0).map(|t| if fwd0 { t } else { t * -1.0 })
        else {
            return false;
        };
        let Some(t1) = edge_tangent_at(body, e1, fwd1).map(|t| if fwd1 { t } else { t * -1.0 })
        else {
            return false;
        };
        t0.dot(t1) >= 0.99
    };
    for w in ordered.windows(2) {
        if !pair_tangent(w[0], w[1]) {
            return false;
        }
    }
    if ordered.len() >= 2 {
        let (e_first, fwd_first) = ordered[0];
        let (e_last, fwd_last) = ordered[ordered.len() - 1];
        let v_start = body.edge(e_first).map(|e| {
            if fwd_first {
                e.vertices[0]
            } else {
                e.vertices[1]
            }
        });
        let v_end = body.edge(e_last).map(|e| {
            if fwd_last {
                e.vertices[1]
            } else {
                e.vertices[0]
            }
        });
        if v_start.is_some()
            && v_start == v_end
            && !pair_tangent(ordered[ordered.len() - 1], ordered[0])
        {
            return false;
        }
    }
    true
}

fn blend_tangent_variable_chain_with_continuity(
    body: &Body,
    ordered: &[(EntityId, bool)],
    laws: &[RadiusLaw],
    chord_width: Option<f64>,
    continuity: BlendContinuity,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let mut ribbons = Vec::with_capacity(ordered.len());
    for (&(eid, _), law) in ordered.iter().zip(laws) {
        ribbons.push(solve_ribbon_data_with_continuity(
            body,
            eid,
            law,
            chord_width,
            continuity,
            tolerance,
        )?);
    }

    let n_rib = ordered.len();
    let chain_closed = {
        let (e_first, fwd_first) = ordered[0];
        let (e_last, fwd_last) = ordered[n_rib - 1];
        let v_start = body.edge(e_first).map(|e| {
            if fwd_first {
                e.vertices[0]
            } else {
                e.vertices[1]
            }
        });
        let v_end = body.edge(e_last).map(|e| {
            if fwd_last {
                e.vertices[1]
            } else {
                e.vertices[0]
            }
        });
        v_start.is_some() && v_start == v_end
    };

    let chain_edge_ids: BTreeSet<u64> = ordered.iter().map(|&(e, _)| e.value()).collect();
    let mut internal_verts: BTreeSet<u64> = BTreeSet::new();
    let mut terminal_verts: Vec<EntityId> = Vec::new();
    for (idx, &(eid, fwd)) in ordered.iter().enumerate() {
        let e = body.edge(eid).ok_or(KernelError::Degenerate {
            what: "missing chain edge",
        })?;
        let v_s = if fwd { e.vertices[0] } else { e.vertices[1] };
        let v_e = if fwd { e.vertices[1] } else { e.vertices[0] };
        if idx > 0 || chain_closed {
            internal_verts.insert(v_s.value());
        } else {
            terminal_verts.push(v_s);
        }
        if idx + 1 < n_rib || chain_closed {
            internal_verts.insert(v_e.value());
        } else {
            terminal_verts.push(v_e);
        }
    }

    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        vertices: body
            .vertices
            .iter()
            .filter(|v| !internal_verts.contains(&v.id.value()) && !terminal_verts.contains(&v.id))
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|e| !chain_edge_ids.contains(&e.id.value()))
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };

    let n_junctions = if chain_closed { n_rib } else { n_rib - 1 };
    for j in 0..n_junctions {
        let i_curr = j;
        let i_next = (j + 1) % n_rib;
        let (_, fwd_c) = ordered[i_curr];
        let (_, fwd_n) = ordered[i_next];
        let end_idx_c = if fwd_c {
            ribbons[i_curr].qa_pts.len() - 1
        } else {
            0
        };
        let start_idx_n = if fwd_n {
            0
        } else {
            ribbons[i_next].qa_pts.len() - 1
        };
        let qa_c = ribbons[i_curr].qa_pts[end_idx_c];
        let qb_c = ribbons[i_curr].qb_pts[end_idx_c];
        let qa_n = ribbons[i_next].qa_pts[start_idx_n];
        let qb_n = ribbons[i_next].qb_pts[start_idx_n];
        let swap_next =
            qa_c.distance(qb_n) + qb_c.distance(qa_n) < qa_c.distance(qa_n) + qb_c.distance(qb_n);
        let (mid_a, mid_b) = if !swap_next {
            (qa_c.midpoint(qa_n), qb_c.midpoint(qb_n))
        } else {
            (qa_c.midpoint(qb_n), qb_c.midpoint(qa_n))
        };
        let mid_c =
            ribbons[i_curr].centers[end_idx_c].midpoint(ribbons[i_next].centers[start_idx_n]);
        ribbons[i_curr].qa_pts[end_idx_c] = mid_a;
        ribbons[i_curr].qb_pts[end_idx_c] = mid_b;
        ribbons[i_curr].centers[end_idx_c] = mid_c;
        if !swap_next {
            ribbons[i_next].qa_pts[start_idx_n] = mid_a;
            ribbons[i_next].qb_pts[start_idx_n] = mid_b;
        } else {
            ribbons[i_next].qb_pts[start_idx_n] = mid_a;
            ribbons[i_next].qa_pts[start_idx_n] = mid_b;
        }
        ribbons[i_next].centers[start_idx_n] = mid_c;
    }

    for rib in &mut ribbons {
        *rib = build_ribbon_from_samples_with_continuity(
            rib.edge_id,
            rib.face_a.clone(),
            rib.face_b.clone(),
            rib.surf_a.clone(),
            rib.surf_b.clone(),
            rib.n_a_mid,
            rib.n_b_mid,
            rib.convex,
            rib.closed,
            rib.p_mid,
            rib.centers.clone(),
            rib.qa_pts.clone(),
            rib.qb_pts.clone(),
            rib.radii.clone(),
            continuity,
            tolerance,
        )?;
    }

    let ctx = parting::PartingContext::default();
    let sew_edge = |sink: &mut Sink,
                    sheet: &Body,
                    se_id: EntityId|
     -> Result<(EntityId, bool), KernelError> {
        let se = sheet.edge(se_id).ok_or(KernelError::Degenerate {
            what: "split sheet missing edge",
        })?;
        let p0 = sheet
            .vertex(se.vertices[0])
            .map(|v| v.point)
            .ok_or(KernelError::Degenerate {
                what: "split sheet missing vertex",
            })?;
        let p1 = sheet
            .vertex(se.vertices[1])
            .map(|v| v.point)
            .ok_or(KernelError::Degenerate {
                what: "split sheet missing vertex",
            })?;
        let sc = sheet.curve(se.curve).ok_or(KernelError::Degenerate {
            what: "split sheet missing curve",
        })?;
        let pm = sc.point_at(0.5);
        let reach = tolerance.linear * 32.0;
        for existing in &sink.edges {
            let ep0 = sink.point_of(existing.vertices[0]);
            let ep1 = sink.point_of(existing.vertices[1]);
            let epm = sink.curves.get(existing.curve.0).map(|c| c.point_at(0.5));
            if let (Some(ep0), Some(ep1), Some(epm)) = (ep0, ep1, epm)
                && epm.distance(pm) <= reach
            {
                if ep0.distance(p0) <= reach && ep1.distance(p1) <= reach {
                    return Ok((existing.id, false));
                }
                if ep0.distance(p1) <= reach && ep1.distance(p0) <= reach {
                    return Ok((existing.id, true));
                }
            }
        }
        let v0 = sink.vertex_at(p0);
        let v1 = sink.vertex_at(p1);
        let new_id = sink.push_edge(sc.clone(), [v0, v1]);
        Ok((new_id, false))
    };

    // Group oriented rail segments per touched face so each shared face is relimited ONCE
    // across its full boundary-to-boundary rail chain.
    struct FaceSeg<'a> {
        rib_idx: usize,
        is_a: bool,
        surf: &'a SurfaceDef,
        rail: &'a CurveDef,
    }
    let mut per_face: BTreeMap<u64, Vec<FaceSeg<'_>>> = BTreeMap::new();
    for (r_idx, rib) in ribbons.iter().enumerate() {
        per_face
            .entry(rib.face_a.id.value())
            .or_default()
            .push(FaceSeg {
                rib_idx: r_idx,
                is_a: true,
                surf: &rib.surf_a,
                rail: &rib.rail_a_curve,
            });
        per_face
            .entry(rib.face_b.id.value())
            .or_default()
            .push(FaceSeg {
                rib_idx: r_idx,
                is_a: false,
                surf: &rib.surf_b,
                rail: &rib.rail_b_curve,
            });
    }

    let first_new_id = first_free_id(body);
    let mut rebuilt_faces: BTreeMap<u64, Face> = BTreeMap::new();
    let mut extra_cyl_faces: Vec<Face> = Vec::new();
    let mut split_cyl_other_chains: Vec<(EntityId, Vec<EntityId>, bool)> = Vec::new();
    let mut rail_edge_for_rib: BTreeMap<(usize, bool), (EntityId, Sense)> = BTreeMap::new();

    for (fid_val, segs) in &per_face {
        let fid = EntityId::new(*fid_val);
        let orig = find_face(body, fid).ok_or(KernelError::Degenerate {
            what: "missing original chain face",
        })?;
        // Orient consecutive rails on this face into one continuous sequence `(rail, reversed)`.
        let mut chain_rails: Vec<(usize, bool, CurveDef, bool)> = Vec::with_capacity(segs.len());
        let first_fwd = ordered[segs[0].rib_idx].1;
        chain_rails.push((
            segs[0].rib_idx,
            segs[0].is_a,
            segs[0].rail.clone(),
            !first_fwd,
        ));
        let mut prev_end = segs[0].rail.point_at(if first_fwd { 1.0 } else { 0.0 });
        for seg in &segs[1..] {
            let p0 = seg.rail.point_at(0.0);
            let p1 = seg.rail.point_at(1.0);
            let rev = p1.distance(prev_end) < p0.distance(prev_end);
            prev_end = if rev { p0 } else { p1 };
            chain_rails.push((seg.rib_idx, seg.is_a, seg.rail.clone(), rev));
        }

        let m = chain_rails.len();
        let closed_loop = chain_closed && (m == n_rib);
        let mut combined_curve = if m == 1 {
            chain_rails[0].2.clone()
        } else {
            let spans = m * 16;
            let eval_concat = |t: f64| -> Point3 {
                let s = (t.clamp(0.0, 1.0) * m as f64).min(m as f64);
                let idx = (s.floor() as usize).min(m - 1);
                let u_loc = (s - idx as f64).clamp(0.0, 1.0);
                let (_, _, ref cv, rev) = chain_rails[idx];
                cv.point_at(if rev { 1.0 - u_loc } else { u_loc })
            };
            let mut ctrl = fit_uniform_cubic(eval_concat, spans)?;
            let n_u = ctrl.len();
            ctrl[0] = eval_concat(0.0);
            ctrl[n_u - 1] = if closed_loop {
                ctrl[0]
            } else {
                eval_concat(1.0)
            };
            CurveDef::Nurbs(
                cadio_model::NurbsCurve::new(3, ctrl, vec![1.0; n_u], uniform_cubic_knots(spans))
                    .map_err(|_| KernelError::Degenerate {
                    what: "failed to construct concatenated chain rail curve",
                })?,
            )
        };
        if !closed_loop {
            let snap_reach = (tolerance.linear * 1024.0).max(5e-4);
            let snap_to_boundary = |pt: Point3| -> Point3 {
                let mut best_d = snap_reach;
                let mut best_pt = pt;
                for l in &orig.loops {
                    for c in &l.coedges {
                        if chain_edge_ids.contains(&c.edge.value()) {
                            continue;
                        }
                        let Some(e) = body.edge(c.edge) else {
                            continue;
                        };
                        for &vid in &e.vertices {
                            if let Some(vp) = body.vertex(vid).map(|v| v.point) {
                                let d = vp.distance(pt);
                                if d < best_d {
                                    best_d = d;
                                    best_pt = vp;
                                }
                            }
                        }
                        if let Some(ec) = body.curve(e.curve) {
                            let mut bt = 0.0;
                            let mut bd = f64::INFINITY;
                            for i in 0..=64 {
                                let t = i as f64 / 64.0;
                                let d = ec.point_at(t).distance(pt);
                                if d < bd {
                                    bd = d;
                                    bt = t;
                                }
                            }
                            let mut lo = (bt - 1.0 / 64.0).max(0.0);
                            let mut hi = (bt + 1.0 / 64.0).min(1.0);
                            for _ in 0..32 {
                                let m1 = lo + (hi - lo) / 3.0;
                                let m2 = hi - (hi - lo) / 3.0;
                                if ec.point_at(m1).distance(pt) < ec.point_at(m2).distance(pt) {
                                    hi = m2;
                                } else {
                                    lo = m1;
                                }
                            }
                            let q = ec.point_at(0.5 * (lo + hi));
                            let d = q.distance(pt);
                            if d < best_d {
                                best_d = d;
                                best_pt = q;
                            }
                        }
                    }
                }
                best_pt
            };
            let p0 = combined_curve.point_at(0.0);
            let p1 = combined_curve.point_at(1.0);
            let q0 = snap_to_boundary(p0);
            let q1 = snap_to_boundary(p1);
            let pin_curve_ends =
                |cv: &CurveDef, s_pt: Option<Point3>, e_pt: Option<Point3>| -> CurveDef {
                    let target_s = s_pt.unwrap_or_else(|| cv.point_at(0.0));
                    let target_e = e_pt.unwrap_or_else(|| cv.point_at(1.0));
                    match cv {
                        CurveDef::Line { .. } => CurveDef::line(target_s, target_e),
                        CurveDef::Nurbs(nc) => {
                            let mut ctrl = nc.control.clone();
                            let last = ctrl.len() - 1;
                            if s_pt.is_some() {
                                ctrl[0] = target_s;
                            }
                            if e_pt.is_some() {
                                ctrl[last] = target_e;
                            }
                            CurveDef::Nurbs(
                                cadio_model::NurbsCurve::new(
                                    nc.degree,
                                    ctrl,
                                    nc.weights.clone(),
                                    nc.knots.clone(),
                                )
                                .unwrap_or_else(|_| nc.clone()),
                            )
                        }
                        other => {
                            let sp = 16usize;
                            if let Ok(mut ctrl) = fit_uniform_cubic(|t| other.point_at(t), sp) {
                                let n_u = ctrl.len();
                                if s_pt.is_some() {
                                    ctrl[0] = target_s;
                                }
                                if e_pt.is_some() {
                                    ctrl[n_u - 1] = target_e;
                                }
                                cadio_model::NurbsCurve::new(
                                    3,
                                    ctrl,
                                    vec![1.0; n_u],
                                    uniform_cubic_knots(sp),
                                )
                                .map(CurveDef::Nurbs)
                                .unwrap_or_else(|_| other.clone())
                            } else {
                                other.clone()
                            }
                        }
                    }
                };
            if q0.distance(p0) > 1e-12 {
                let first_rev = chain_rails[0].3;
                chain_rails[0].2 = pin_curve_ends(
                    &chain_rails[0].2,
                    (!first_rev).then_some(q0),
                    first_rev.then_some(q0),
                );
            }
            if q1.distance(p1) > 1e-12 {
                let last_rev = chain_rails[m - 1].3;
                chain_rails[m - 1].2 = pin_curve_ends(
                    &chain_rails[m - 1].2,
                    last_rev.then_some(q1),
                    (!last_rev).then_some(q1),
                );
            }
            if q0.distance(p0) > 1e-12 || q1.distance(p1) > 1e-12 {
                combined_curve = pin_curve_ends(
                    &combined_curve,
                    (q0.distance(p0) > 1e-12).then_some(q0),
                    (q1.distance(p1) > 1e-12).then_some(q1),
                );
            }
        }

        let surf = segs[0].surf;
        let dom = parting::PartingContext::face_domain(body, orig);
        let mut split_body = body.clone();
        let mut updates: Vec<(usize, usize, cadio_model::PCurve)> = Vec::new();
        for (li, l) in orig.loops.iter().enumerate() {
            for (ci, c) in l.coedges.iter().enumerate() {
                if c.pcurve.is_none()
                    && let Some(e) = split_body.edge(c.edge)
                    && let Some(ec) = split_body.curve(e.curve)
                    && let Some(pc) =
                        parting::PartingContext::project_curve_pcurve(surf, dom, ec, tolerance)
                {
                    updates.push((li, ci, pc));
                }
            }
        }
        if let Some(f) = split_body
            .shells
            .iter_mut()
            .flat_map(|s| s.faces.iter_mut())
            .find(|f| f.id == fid)
        {
            for (li, ci, pc) in updates {
                f.loops[li].coedges[ci].pcurve = Some(pc);
            }
        }
        let pc =
            parting::PartingContext::project_curve_pcurve(surf, dom, &combined_curve, tolerance)
                .ok_or_else(|| refuse("failed to project chain parting rail"))?;
        let (pu_cyl, pv_cyl) = crate::surface_eval::SurfaceEval::period(surf);
        let is_closed_cyl_seam = closed_loop
            && matches!(surf, SurfaceDef::Cylinder { .. })
            && (pu_cyl.is_some_and(|p| {
                let mut u_min = f64::INFINITY;
                let mut u_max = f64::NEG_INFINITY;
                for i in 0..=16 {
                    let u = pc.point_at(i as f64 / 16.0).x;
                    u_min = u_min.min(u);
                    u_max = u_max.max(u);
                }
                (u_max - u_min) > 0.5 * p
            }) || pv_cyl
                .is_some_and(|p| (pc.point_at(1.0).y - pc.point_at(0.0).y).abs() > 0.5 * p));
        let is_exact_chain_loop = closed_loop
            && orig.loops.len() > 1
            && orig.loops.iter().any(|l| {
                !l.coedges.is_empty()
                    && l.coedges
                        .iter()
                        .all(|c| chain_edge_ids.contains(&c.edge.value()))
            });
        let orig_seam_eid: Option<EntityId> = if orig.loops.len() == 1 {
            let mut dir_seen: BTreeMap<u64, (bool, bool)> = BTreeMap::new();
            for c in &orig.loops[0].coedges {
                let entry = dir_seen.entry(c.edge.value()).or_insert((false, false));
                match c.sense {
                    Sense::Forward => entry.0 = true,
                    Sense::Reversed => entry.1 = true,
                }
            }
            let seam_ids: Vec<u64> = dir_seen
                .into_iter()
                .filter_map(|(id, (f, r))| (f && r).then_some(id))
                .collect();
            if seam_ids.len() == 1 {
                Some(EntityId::new(seam_ids[0]))
            } else {
                None
            }
        } else {
            None
        };
        let is_closed_nurbs_seam =
            closed_loop && matches!(surf, SurfaceDef::Nurbs(_)) && orig_seam_eid.is_some();
        if is_closed_cyl_seam || is_exact_chain_loop || is_closed_nurbs_seam {
            let first_eid = ordered[chain_rails[0].0].0;
            let orig_sense = orig
                .loops
                .iter()
                .flat_map(|l| &l.coedges)
                .find(|c| c.edge == first_eid)
                .map_or(Sense::Forward, |c| c.sense);
            if let Some(orig_cv) = body.edge(first_eid).and_then(|e| body.curve(e.curve))
                && let Some(orig_dir) =
                    (orig_cv.point_at(0.55) - orig_cv.point_at(0.45)).normalized()
            {
                let signed_orig = if orig_sense == Sense::Forward {
                    orig_dir
                } else {
                    orig_dir * -1.0
                };
                let (ref seg_cv0, seg_rev0) = (chain_rails[0].2.clone(), chain_rails[0].3);
                let seg_dir = if seg_rev0 {
                    seg_cv0.point_at(0.45) - seg_cv0.point_at(0.55)
                } else {
                    seg_cv0.point_at(0.55) - seg_cv0.point_at(0.45)
                };
                if signed_orig.dot(seg_dir) < 0.0 {
                    chain_rails.reverse();
                    for item in &mut chain_rails {
                        item.3 = !item.3;
                    }
                }
            }
            let first_start = chain_rails[0]
                .2
                .point_at(if chain_rails[0].3 { 1.0 } else { 0.0 });
            let v0 = sink.vertex_at(first_start);
            let mut sub_coedges = Vec::with_capacity(m);
            let mut cur_v = v0;
            for (k, &(rib_idx, is_a, ref seg_cv, seg_rev)) in chain_rails.iter().enumerate() {
                let next_v = if k + 1 == m {
                    v0
                } else {
                    sink.vertex_at(seg_cv.point_at(if seg_rev { 0.0 } else { 1.0 }))
                };
                let oriented_endpoints = if seg_rev {
                    [next_v, cur_v]
                } else {
                    [cur_v, next_v]
                };
                let sub_eid = sink.push_edge(seg_cv.clone(), oriented_endpoints);
                let sub_sense = if seg_rev {
                    Sense::Reversed
                } else {
                    Sense::Forward
                };
                rail_edge_for_rib.insert((rib_idx, is_a), (sub_eid, sub_sense));
                sub_coedges.push(Coedge {
                    edge: sub_eid,
                    sense: sub_sense,
                    pcurve: None,
                });
                cur_v = next_v;
            }
            let mut kept_other_coedges: Vec<Coedge> = Vec::new();
            for l in &orig.loops {
                for c in &l.coedges {
                    if chain_edge_ids.contains(&c.edge.value()) {
                        continue;
                    }
                    if orig.loops.len() == 1
                        && let Some(e) = body.edge(c.edge)
                        && e.vertices[0] != e.vertices[1]
                        && (internal_verts.contains(&e.vertices[0].value())
                            || internal_verts.contains(&e.vertices[1].value()))
                    {
                        continue;
                    }
                    kept_other_coedges.push(c.clone());
                }
            }
            let mut rebuilt = if orig.loops.len() == 1 && !kept_other_coedges.is_empty() {
                Face {
                    id: orig.id,
                    surface: orig.surface,
                    sense: orig.sense,
                    loops: vec![
                        Loop {
                            coedges: kept_other_coedges.clone(),
                            split: None,
                            internal: false,
                        },
                        Loop {
                            coedges: sub_coedges.clone(),
                            split: None,
                            internal: false,
                        },
                    ],
                    domain: orig.domain,
                    tolerance: orig.tolerance,
                }
            } else {
                let mut f_out = orig.clone();
                let loop_idx = f_out
                    .loops
                    .iter()
                    .position(|l| {
                        l.coedges
                            .iter()
                            .any(|c| chain_edge_ids.contains(&c.edge.value()))
                    })
                    .unwrap_or(0);
                if let Some(l) = f_out.loops.get_mut(loop_idx) {
                    l.coedges = sub_coedges.clone();
                }
                f_out
            };

            // If a closed `Cylinder` face has a single closed opposite loop edge (e.g. `top_rim`)
            // and `m >= 2` rail edges, split the cylinder into `m` non-periodic exact NURBS
            // sectors so every intermediate rail vertex stitches watertightly in `tessellate`.
            if let SurfaceDef::Cylinder {
                origin,
                axis,
                radius: cyl_r,
            } = *surf
                && kept_other_coedges.len() == 1
                && sub_coedges.len() >= 2
                && let Some(axis_u) = axis.normalized()
                && let Some(other_idx) = sink
                    .edges
                    .iter()
                    .position(|e| e.id == kept_other_coedges[0].edge)
                && sink.edges[other_idx].vertices[0] == sink.edges[other_idx].vertices[1]
                && let Some(other_curve) = sink.curves.get(sink.edges[other_idx].curve.0).cloned()
            {
                let other_e_id = kept_other_coedges[0].edge;
                let (right, up) = CurveDef::basis(axis_u);
                let ang_of = |p: Point3| (p - origin).dot(up).atan2((p - origin).dot(right));
                let mut sector_verts: Vec<(EntityId, Point3, f64, EntityId, Sense, f64)> =
                    Vec::with_capacity(sub_coedges.len());
                for sc in &sub_coedges {
                    let Some(e) = sink.edges.iter().find(|e| e.id == sc.edge) else {
                        break;
                    };
                    let sv = if sc.sense == Sense::Forward {
                        e.vertices[0]
                    } else {
                        e.vertices[1]
                    };
                    let sp = sink.point_of(sv).unwrap_or(origin);
                    let th = ang_of(sp);
                    let pm = sink.curves.get(e.curve.0).map_or(sp, |cv| cv.point_at(0.5));
                    sector_verts.push((sv, sp, th, sc.edge, sc.sense, ang_of(pm)));
                }
                if sector_verts.len() == sub_coedges.len() {
                    let mut total_da = 0.0;
                    let mut sectors: Vec<(f64, f64, EntityId, Sense)> =
                        Vec::with_capacity(sector_verts.len());
                    for k in 0..sector_verts.len() {
                        let (_, _, a0, eid, esense, amid) = sector_verts[k];
                        let (_, _, a1, _, _, _) = sector_verts[(k + 1) % sector_verts.len()];
                        let d_mid = (amid - a0).rem_euclid(TAU);
                        let da = if d_mid <= std::f64::consts::PI {
                            let mut d = (a1 - a0).rem_euclid(TAU);
                            if d < 1e-6 {
                                d = TAU;
                            }
                            d
                        } else {
                            let mut d = (a1 - a0).rem_euclid(TAU) - TAU;
                            if d > -1e-6 {
                                d = -TAU;
                            }
                            d
                        };
                        total_da += da;
                        sectors.push((a0, da, eid, esense));
                    }
                    if (total_da.abs() - TAU).abs() <= 1e-2 {
                        let mut other_pts_and_curves: Vec<(Point3, CurveDef)> =
                            Vec::with_capacity(sectors.len());
                        let mut z_min = f64::INFINITY;
                        let mut z_max = f64::NEG_INFINITY;
                        for (k, &(a0, da, eid, _)) in sectors.iter().enumerate() {
                            if let Some(e) = sink.edges.iter().find(|e| e.id == eid)
                                && let Some(cv) = sink.curves.get(e.curve.0)
                            {
                                for i in 0..=32 {
                                    let z = (cv.point_at(i as f64 / 32.0) - origin).dot(axis_u);
                                    z_min = z_min.min(z);
                                    z_max = z_max.max(z);
                                }
                            }
                            let next_a = sectors[(k + 1) % sectors.len()].0;
                            let c_other_pt = |ang: f64| -> Point3 {
                                match &other_curve {
                                    CurveDef::Circle {
                                        centre: c_o,
                                        radius: r_o,
                                        ..
                                    } => {
                                        let dir = right * ang.cos() + up * ang.sin();
                                        *c_o + dir * *r_o
                                    }
                                    CurveDef::Nurbs(oc) => {
                                        let [lo, hi] = oc.domain();
                                        let mut best_p = oc.point_at(lo);
                                        let mut best_d = f64::INFINITY;
                                        for i in 0..256 {
                                            let pt =
                                                oc.point_at(lo + (hi - lo) * (i as f64 / 256.0));
                                            let mut d = (ang_of(pt) - ang).rem_euclid(TAU);
                                            if d > std::f64::consts::PI {
                                                d -= TAU;
                                            }
                                            if d.abs() < best_d {
                                                best_d = d.abs();
                                                best_p = pt;
                                            }
                                        }
                                        best_p
                                    }
                                    other => other.point_at(0.0),
                                }
                            };
                            let p_o0 = c_other_pt(a0);
                            let _ = next_a;
                            let c_sec = match &other_curve {
                                CurveDef::Circle {
                                    centre: c_o,
                                    radius: r_o,
                                    ..
                                } => {
                                    let dir = if da > 0.0 { axis_u } else { axis_u * -1.0 };
                                    let (br, bu) = CurveDef::basis(dir);
                                    let rad0 = (p_o0 - *c_o) - axis_u * (p_o0 - *c_o).dot(axis_u);
                                    let s0 = rad0.dot(bu).atan2(rad0.dot(br));
                                    CurveDef::Circle {
                                        centre: *c_o,
                                        normal: dir,
                                        radius: *r_o,
                                        start: s0,
                                        span: da.abs(),
                                    }
                                }
                                CurveDef::Nurbs(oc) => {
                                    let [lo, hi] = oc.domain();
                                    let eval_ang = |ang: f64| -> Point3 {
                                        let mut best_p = oc.point_at(lo);
                                        let mut best_d = f64::INFINITY;
                                        for i in 0..256 {
                                            let pt =
                                                oc.point_at(lo + (hi - lo) * (i as f64 / 256.0));
                                            let mut d = (ang_of(pt) - ang).rem_euclid(TAU);
                                            if d > std::f64::consts::PI {
                                                d -= TAU;
                                            }
                                            if d.abs() < best_d {
                                                best_d = d.abs();
                                                best_p = pt;
                                            }
                                        }
                                        best_p
                                    };
                                    let ctrl = fit_uniform_cubic(|t| eval_ang(a0 + da * t), 16)
                                        .unwrap_or_default();
                                    let nu = ctrl.len();
                                    CurveDef::Nurbs(
                                        cadio_model::NurbsCurve::new(
                                            3,
                                            ctrl,
                                            vec![1.0; nu],
                                            uniform_cubic_knots(16),
                                        )
                                        .unwrap_or_else(|_| oc.clone()),
                                    )
                                }
                                other => other.clone(),
                            };
                            for i in 0..=16 {
                                let z = (c_sec.point_at(i as f64 / 16.0) - origin).dot(axis_u);
                                z_min = z_min.min(z);
                                z_max = z_max.max(z);
                            }
                            other_pts_and_curves.push((p_o0, c_sec));
                        }
                        let z0 = z_min - cyl_r * 0.1;
                        let z1 = z_max + cyl_r * 0.1;
                        let m_sec = sectors.len();
                        let mut ov_ids = Vec::with_capacity(m_sec);
                        let mut sw_ids = Vec::with_capacity(m_sec);
                        for k in 0..m_sec {
                            let ov = sink.vertex_at(other_pts_and_curves[k].0);
                            ov_ids.push(ov);
                            let sw = sink.push_edge(
                                CurveDef::line(sector_verts[k].1, other_pts_and_curves[k].0),
                                [sector_verts[k].0, ov],
                            );
                            sw_ids.push(sw);
                        }
                        let mut oe_ids = Vec::with_capacity(m_sec);
                        for k in 0..m_sec {
                            let oe = sink.push_edge(
                                other_pts_and_curves[k].1.clone(),
                                [ov_ids[k], ov_ids[(k + 1) % m_sec]],
                            );
                            oe_ids.push(oe);
                        }
                        let mut sector_faces: Vec<Face> = Vec::with_capacity(m_sec);
                        for k in 0..m_sec {
                            let (a0, da, eid, esense) = sectors[k];
                            let kn = (k + 1) % m_sec;
                            let n_sub =
                                ((da.abs() / std::f64::consts::FRAC_PI_3).ceil() as usize).max(1);
                            let da_sub = da / n_sub as f64;
                            let w_q = (da_sub.abs() * 0.5).cos().max(1e-4);
                            let n_ctrl_u = 2 * n_sub + 1;
                            let mut ctrl = Vec::with_capacity(n_ctrl_u);
                            let mut wts = Vec::with_capacity(n_ctrl_u);
                            for idx_u in 0..n_ctrl_u {
                                let (ang, scale, w) = if idx_u % 2 == 0 {
                                    let s = idx_u / 2;
                                    (a0 + da_sub * s as f64, cyl_r, 1.0)
                                } else {
                                    let s = idx_u / 2;
                                    (a0 + da_sub * (s as f64 + 0.5), cyl_r / w_q, w_q)
                                };
                                let radial = (right * ang.cos() + up * ang.sin()) * scale;
                                ctrl.push(vec![
                                    origin + radial + axis_u * z0,
                                    origin + radial + axis_u * z1,
                                ]);
                                wts.push(vec![w, w]);
                            }
                            let mut knots_u = Vec::with_capacity(n_ctrl_u + 3);
                            knots_u.extend_from_slice(&[0.0, 0.0, 0.0]);
                            for s in 1..n_sub {
                                let kv = s as f64 / n_sub as f64;
                                knots_u.push(kv);
                                knots_u.push(kv);
                            }
                            knots_u.extend_from_slice(&[1.0, 1.0, 1.0]);
                            if let Ok(ns) = NurbsSurface::new(
                                2,
                                1,
                                ctrl,
                                wts,
                                knots_u,
                                vec![0.0, 0.0, 1.0, 1.0],
                            ) {
                                let (du, dv) = ns.domain();
                                let dom_s = Domain::new(du[0], du[1], dv[0], dv[1]);
                                let sdef = SurfaceDef::Nurbs(Box::new(ns));
                                let mid_ang = a0 + da * 0.5;
                                let mid_rad = right * mid_ang.cos() + up * mid_ang.sin();
                                let sref = sink.push_surface(sdef);
                                let v_of_pt = |p: Point3| -> f64 {
                                    ((p - origin).dot(axis_u) - z0) / (z1 - z0)
                                };
                                let v_sk = v_of_pt(sector_verts[k].1);
                                let v_ok = v_of_pt(other_pts_and_curves[k].0);
                                let v_skn = v_of_pt(sector_verts[kn].1);
                                let v_okn = v_of_pt(other_pts_and_curves[kn].0);
                                let mut f_sec = Face {
                                    id: if k == 0 { orig.id } else { sink.builder.id() },
                                    surface: sref,
                                    sense: orig.sense,
                                    loops: vec![Loop {
                                        coedges: vec![
                                            Coedge {
                                                edge: eid,
                                                sense: esense,
                                                pcurve: None,
                                            },
                                            Coedge {
                                                edge: sw_ids[kn],
                                                sense: Sense::Forward,
                                                pcurve: Some(cadio_model::PCurve::Line2 {
                                                    from: Point2::new(1.0, v_skn),
                                                    to: Point2::new(1.0, v_okn),
                                                }),
                                            },
                                            Coedge {
                                                edge: oe_ids[k],
                                                sense: Sense::Reversed,
                                                pcurve: None,
                                            },
                                            Coedge {
                                                edge: sw_ids[k],
                                                sense: Sense::Reversed,
                                                pcurve: Some(cadio_model::PCurve::Line2 {
                                                    from: Point2::new(0.0, v_sk),
                                                    to: Point2::new(0.0, v_ok),
                                                }),
                                            },
                                        ],
                                        split: None,
                                        internal: false,
                                    }],
                                    domain: Some(dom_s),
                                    tolerance,
                                };
                                let _ = mid_rad;
                                ensure_face_pcurves(&sink, &mut f_sec, tolerance);
                                sector_faces.push(f_sec);
                            }
                        }
                        if sector_faces.len() == m_sec {
                            let old_other_sense = body
                                .shells
                                .iter()
                                .flat_map(|s| &s.faces)
                                .filter(|f| f.id != orig.id)
                                .flat_map(|f| f.loops.iter())
                                .flat_map(|l| l.coedges.iter())
                                .find(|c| c.edge == other_e_id)
                                .map_or(Sense::Forward, |c| c.sense);
                            // `sector_faces` carry `oe_ids[k]` as `Sense::Reversed`, so the adjacent
                            // face needs `oe_ids` as `Sense::Forward` (`flipped` if `old_other_sense` was `Reversed`).
                            let other_flipped = old_other_sense == Sense::Reversed;
                            split_cyl_other_chains.push((other_e_id, oe_ids, other_flipped));
                            rebuilt = sector_faces.remove(0);
                            extra_cyl_faces.extend(sector_faces);
                        }
                    }
                }
            } else if is_closed_nurbs_seam
                && let SurfaceDef::Nurbs(ref ns_box) = *surf
                && kept_other_coedges.len() >= 2
                && sub_coedges.len() >= 2
            {
                use crate::surface_eval::SurfaceEval;
                let ns = (**ns_box).clone();
                let ([u0, u1], _) = ns.domain();
                let du = u1 - u0;
                let u_mid = 0.5 * (u0 + u1);
                let stitch_closed_u_shifted = |ns_low: &NurbsSurface,
                                               ns_high: &NurbsSurface|
                 -> Option<NurbsSurface> {
                    let p = ns_high.degree_u;
                    let nh = ns_high.control.len();
                    let nl = ns_low.control.len();
                    let cols = ns_high.control[0].len();
                    if nh < p + 1 || nl < p + 1 || ns_low.control[0].len() != cols {
                        return None;
                    }
                    for j in 0..cols {
                        if ns_high.control[nh - 1][j].distance(ns_low.control[0][j])
                            > tolerance.linear * 64.0
                        {
                            return None;
                        }
                    }
                    let w_scale = ns_high.weights[nh - 1][0] / ns_low.weights[0][0];
                    if !w_scale.is_finite() || w_scale <= 0.0 {
                        return None;
                    }
                    for j in 0..cols {
                        if (ns_high.weights[nh - 1][j] - ns_low.weights[0][j] * w_scale).abs()
                            > 1e-4
                        {
                            return None;
                        }
                    }
                    let l_h = u1 - u_mid;
                    let mut ctrl = Vec::with_capacity(nh + nl - 1);
                    let mut wts = Vec::with_capacity(nh + nl - 1);
                    ctrl.extend(ns_high.control.iter().cloned());
                    wts.extend(ns_high.weights.iter().cloned());
                    for i in 1..nl {
                        ctrl.push(ns_low.control[i].clone());
                        wts.push(ns_low.weights[i].iter().map(|&w| w * w_scale).collect());
                    }
                    let mut knots_u =
                        Vec::with_capacity(ns_high.knots_u.len() + ns_low.knots_u.len() - p - 2);
                    for &k in &ns_high.knots_u[..ns_high.knots_u.len() - 1] {
                        knots_u.push(k - u_mid);
                    }
                    for &k in &ns_low.knots_u[(p + 1)..] {
                        knots_u.push(l_h + (k - u0));
                    }
                    NurbsSurface::new(
                        p,
                        ns_high.degree_v,
                        ctrl,
                        wts,
                        knots_u,
                        ns_high.knots_v.clone(),
                    )
                    .ok()
                };
                if let Ok((ns_low, ns_high)) = crate::nurbs_ops::split_surface_u(&ns, u_mid)
                    && let Some(ns_shifted) = stitch_closed_u_shifted(&ns_low, &ns_high)
                {
                    let start_v_of = |c: &Coedge| -> Option<EntityId> {
                        sink.edges.iter().find(|e| e.id == c.edge).map(|e| {
                            if c.sense == Sense::Forward {
                                e.vertices[0]
                            } else {
                                e.vertices[1]
                            }
                        })
                    };
                    let end_v_of = |c: &Coedge| -> Option<EntityId> {
                        sink.edges.iter().find(|e| e.id == c.edge).map(|e| {
                            if c.sense == Sense::Forward {
                                e.vertices[1]
                            } else {
                                e.vertices[0]
                            }
                        })
                    };
                    let mut a_verts: Vec<(usize, EntityId, Point3, f64, f64)> = Vec::new();
                    for (idx, c) in sub_coedges.iter().enumerate() {
                        if let Some(vid) = start_v_of(c)
                            && let Some(pt) = sink.point_of(vid)
                            && let Some(pr) = surf.closest_point(pt, orig.domain, tolerance.linear)
                        {
                            a_verts.push((idx, vid, pt, pr.u, pr.v));
                        }
                    }
                    let mut b_verts: Vec<(usize, EntityId, Point3, f64, f64)> = Vec::new();
                    for (idx, c) in kept_other_coedges.iter().enumerate() {
                        if let Some(vid) = start_v_of(c)
                            && let Some(pt) = sink.point_of(vid)
                            && let Some(pr) = surf.closest_point(pt, orig.domain, tolerance.linear)
                        {
                            b_verts.push((idx, vid, pt, pr.u, pr.v));
                        }
                    }
                    let pick_near = |list: &[(usize, EntityId, Point3, f64, f64)],
                                     lo: f64,
                                     hi: f64,
                                     target: f64| {
                        list.iter()
                            .filter(|(_, _, _, u, _)| *u >= lo && *u <= hi)
                            .min_by(|a, b| (a.3 - target).abs().total_cmp(&(b.3 - target).abs()))
                            .copied()
                    };
                    let a0_opt =
                        pick_near(&a_verts, u0 + 0.01 * du, u_mid - 0.01 * du, u0 + 0.25 * du)
                            .or_else(|| pick_near(&a_verts, u0 + 1e-4 * du, u_mid, u0 + 0.25 * du));
                    let a1_opt =
                        pick_near(&a_verts, u_mid + 0.01 * du, u1 - 0.01 * du, u0 + 0.75 * du)
                            .or_else(|| pick_near(&a_verts, u_mid, u1 - 1e-4 * du, u0 + 0.75 * du));
                    if let (Some(va0_info), Some(va1_info)) = (a0_opt, a1_opt)
                        && va0_info.1 != va1_info.1
                    {
                        let b0_opt =
                            pick_near(&b_verts, u0 + 0.01 * du, u_mid - 0.01 * du, va0_info.3)
                                .or_else(|| pick_near(&b_verts, u0, u_mid, va0_info.3));
                        let b1_opt =
                            pick_near(&b_verts, u_mid + 0.01 * du, u1 - 0.01 * du, va1_info.3)
                                .or_else(|| pick_near(&b_verts, u_mid, u1, va1_info.3));
                        if let (Some(vb0_info), Some(vb1_info)) = (b0_opt, b1_opt)
                            && vb0_info.1 != vb1_info.1
                        {
                            let walk_slice =
                                |list: &[Coedge], from_i: usize, to_i: usize| -> Vec<Coedge> {
                                    let n = list.len();
                                    let mut out = Vec::new();
                                    let mut i = from_i;
                                    while i != to_i {
                                        out.push(list[i].clone());
                                        i = (i + 1) % n;
                                    }
                                    out
                                };
                            let slice_mid_u = |slice: &[Coedge]| -> f64 {
                                let Some(mid_c) = slice.get(slice.len() / 2) else {
                                    return f64::INFINITY;
                                };
                                let Some(pm) = sink
                                    .edges
                                    .iter()
                                    .find(|e| e.id == mid_c.edge)
                                    .and_then(|e| sink.curves.get(e.curve.0))
                                    .map(|cv| cv.point_at(0.5))
                                else {
                                    return f64::INFINITY;
                                };
                                surf.closest_point(pm, orig.domain, tolerance.linear)
                                    .map_or(f64::INFINITY, |pr| (pr.u - u_mid).abs())
                            };
                            let bot_01 = walk_slice(&kept_other_coedges, vb0_info.0, vb1_info.0);
                            let bot_10 = walk_slice(&kept_other_coedges, vb1_info.0, vb0_info.0);
                            let top_01 = walk_slice(&sub_coedges, va0_info.0, va1_info.0);
                            let top_10 = walk_slice(&sub_coedges, va1_info.0, va0_info.0);
                            let bot_01_is_mid = slice_mid_u(&bot_01) <= slice_mid_u(&bot_10);
                            let (bot_mid, bot_wrap, b_start_info, b_end_info) = if bot_01_is_mid {
                                (bot_01, bot_10, vb0_info, vb1_info)
                            } else {
                                (bot_10, bot_01, vb1_info, vb0_info)
                            };
                            let (top_mid, top_wrap, a_start_info, a_end_info) =
                                if end_v_of(bot_mid.last().unwrap()) == Some(b_end_info.1)
                                    && start_v_of(&top_10[0]) == Some(va1_info.1)
                                    && bot_01_is_mid
                                {
                                    (top_10, top_01, va0_info, va1_info)
                                } else if !bot_01_is_mid
                                    && start_v_of(&top_01[0]) == Some(va0_info.1)
                                {
                                    (top_01, top_10, va1_info, va0_info)
                                } else {
                                    (Vec::new(), Vec::new(), va0_info, va1_info)
                                };
                            if !bot_mid.is_empty() && !top_mid.is_empty() {
                                let make_cut_edge =
                                    |sink: &mut Sink,
                                     b_info: (usize, EntityId, Point3, f64, f64),
                                     a_info: (usize, EntityId, Point3, f64, f64)|
                                     -> EntityId {
                                        let straight = CurveDef::line(b_info.2, a_info.2);
                                        let max_dev = (1..16)
                                            .map(|s| {
                                                let t = s as f64 / 16.0;
                                                let ps = surf
                                                    .eval(
                                                        b_info.3 + (a_info.3 - b_info.3) * t,
                                                        b_info.4 + (a_info.4 - b_info.4) * t,
                                                    )
                                                    .point;
                                                ps.distance(straight.point_at(t))
                                            })
                                            .fold(0.0_f64, f64::max);
                                        let cv = if max_dev <= tolerance.linear * 0.5 {
                                            straight
                                        } else if let Ok(mut ctrl) = fit_uniform_cubic(
                                            |t| {
                                                surf.eval(
                                                    b_info.3 + (a_info.3 - b_info.3) * t,
                                                    b_info.4 + (a_info.4 - b_info.4) * t,
                                                )
                                                .point
                                            },
                                            8,
                                        ) {
                                            let nc = ctrl.len();
                                            ctrl[0] = b_info.2;
                                            ctrl[nc - 1] = a_info.2;
                                            CurveDef::Nurbs(
                                                cadio_model::NurbsCurve::new(
                                                    3,
                                                    ctrl,
                                                    vec![1.0; nc],
                                                    uniform_cubic_knots(8),
                                                )
                                                .unwrap_or_else(|_| unreachable!()),
                                            )
                                        } else {
                                            straight
                                        };
                                        sink.push_edge(cv, [b_info.1, a_info.1])
                                    };
                                let e_cut_start =
                                    make_cut_edge(&mut sink, b_start_info, a_start_info);
                                let e_cut_end = make_cut_edge(&mut sink, b_end_info, a_end_info);
                                let mut loop_mid =
                                    Vec::with_capacity(bot_mid.len() + top_mid.len() + 2);
                                loop_mid.extend(bot_mid);
                                loop_mid.push(Coedge {
                                    edge: e_cut_end,
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                                loop_mid.extend(top_mid);
                                loop_mid.push(Coedge {
                                    edge: e_cut_start,
                                    sense: Sense::Reversed,
                                    pcurve: None,
                                });
                                rebuilt = Face {
                                    id: orig.id,
                                    surface: orig.surface,
                                    sense: orig.sense,
                                    loops: vec![Loop {
                                        coedges: loop_mid,
                                        split: None,
                                        internal: false,
                                    }],
                                    domain: orig.domain,
                                    tolerance: orig.tolerance,
                                };
                                let (s_du, s_dv) = ns_shifted.domain();
                                let l_h = u1 - u_mid;
                                let map_u_to_shift = |u_val: f64, is_high: bool| -> f64 {
                                    if is_high {
                                        u_val - u_mid
                                    } else {
                                        l_h + (u_val - u0)
                                    }
                                };
                                let bot_wrap_mapped: Vec<Coedge> = bot_wrap
                                    .into_iter()
                                    .map(|mut c| {
                                        c.pcurve = match c.pcurve {
                                            Some(cadio_model::PCurve::Line2 { from, to }) => {
                                                let mid_u = 0.5 * (from.x + to.x);
                                                let is_high = mid_u >= u_mid;
                                                Some(cadio_model::PCurve::Line2 {
                                                    from: Point2::new(
                                                        map_u_to_shift(from.x, is_high),
                                                        from.y,
                                                    ),
                                                    to: Point2::new(
                                                        map_u_to_shift(to.x, is_high),
                                                        to.y,
                                                    ),
                                                })
                                            }
                                            Some(cadio_model::PCurve::Nurbs2(mut n2)) => {
                                                let mid_u = if let Some(first) = n2.control.first()
                                                    && let Some(last) = n2.control.last()
                                                {
                                                    0.5 * (first.x + last.x)
                                                } else {
                                                    u0
                                                };
                                                let is_high = mid_u >= u_mid;
                                                for pt in &mut n2.control {
                                                    pt.x = map_u_to_shift(pt.x, is_high);
                                                }
                                                Some(cadio_model::PCurve::Nurbs2(n2))
                                            }
                                            _ => None,
                                        };
                                        c
                                    })
                                    .collect();
                                let sref_shift =
                                    sink.push_surface(SurfaceDef::Nurbs(Box::new(ns_shifted)));
                                let mut loop_wrap =
                                    Vec::with_capacity(bot_wrap_mapped.len() + top_wrap.len() + 2);
                                loop_wrap.extend(bot_wrap_mapped);
                                loop_wrap.push(Coedge {
                                    edge: e_cut_start,
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                                loop_wrap.extend(top_wrap);
                                loop_wrap.push(Coedge {
                                    edge: e_cut_end,
                                    sense: Sense::Reversed,
                                    pcurve: None,
                                });
                                let mut half_1 = Face {
                                    id: sink.builder.id(),
                                    surface: sref_shift,
                                    sense: orig.sense,
                                    loops: vec![Loop {
                                        coedges: loop_wrap,
                                        split: None,
                                        internal: false,
                                    }],
                                    domain: Some(Domain::new(s_du[0], s_du[1], s_dv[0], s_dv[1])),
                                    tolerance: orig.tolerance,
                                };
                                ensure_face_pcurves(&sink, &mut half_1, tolerance);
                                extra_cyl_faces.push(half_1);
                            }
                        }
                    }
                }
            }
            ensure_face_pcurves(&sink, &mut rebuilt, tolerance);
            rebuilt_faces.insert(*fid_val, rebuilt);
            continue;
        }
        let split =
            crate::face_split::SplitCurve::new(combined_curve.clone(), pc.clone(), closed_loop);
        let res = ctx
            .relimit_face(&split_body, fid, &[split], tolerance)
            .map_err(|err| refuse(format!("chain relimit failed: {err}")))?;
        let chain_mids: Vec<Point3> = ordered
            .iter()
            .filter_map(|&(eid, _)| {
                body.edge(eid)
                    .and_then(|e| body.curve(e.curve))
                    .map(|c| c.point_at(0.5))
            })
            .collect();
        let orig_chain_mid = body
            .edge(ordered[chain_rails[0].0].0)
            .and_then(|e| body.curve(e.curve))
            .map(|c| c.point_at(0.5))
            .unwrap_or_else(|| combined_curve.point_at(0.5));
        let mut best_clean: Option<(f64, Face)> = None;
        let mut best_any: Option<(f64, Face)> = None;
        for sub_id in &res.face_ids {
            let Some(f) = find_face(&res.sheet, *sub_id) else {
                continue;
            };
            let touches_orig_chain = f.loops.iter().flat_map(|l| &l.coedges).any(|c| {
                res.sheet
                    .edge(c.edge)
                    .and_then(|e| res.sheet.curve(e.curve))
                    .is_some_and(|cv| {
                        let pm = cv.point_at(0.5);
                        chain_mids
                            .iter()
                            .any(|&om| pm.distance(om) <= tolerance.linear * 64.0)
                    })
            });
            let mut sum = Vector3::new(0.0, 0.0, 0.0);
            let mut count = 0usize;
            for l in &f.loops {
                for c in &l.coedges {
                    if let Some(e) = res.sheet.edge(c.edge) {
                        for vid in e.vertices {
                            if let Some(v) = res.sheet.vertex(vid) {
                                sum = sum + Vector3::from(v.point);
                                count += 1;
                            }
                        }
                    }
                }
            }
            let centroid_dist = if count > 0 {
                let inv = 1.0 / count as f64;
                Point3::new(sum.x * inv, sum.y * inv, sum.z * inv).distance(orig_chain_mid)
            } else {
                0.0
            };
            if !touches_orig_chain
                && (!closed_loop || f.loops.len() == orig.loops.len())
                && best_clean.as_ref().is_none_or(|(d, _)| centroid_dist > *d)
            {
                best_clean = Some((centroid_dist, f.clone()));
            }
            if best_any.as_ref().is_none_or(|(d, _)| centroid_dist > *d) {
                best_any = Some((centroid_dist, f.clone()));
            }
        }
        let kept = best_clean
            .or(best_any)
            .map(|(_, f)| f)
            .ok_or_else(|| refuse("chain relimit kept no face region"))?;

        let mut loops = Vec::with_capacity(kept.loops.len());
        for l in &kept.loops {
            let mut coedges = Vec::with_capacity(l.coedges.len());
            for c in &l.coedges {
                let (eid, flipped) = sew_edge(&mut sink, &res.sheet, c.edge)?;
                let pc = c
                    .pcurve
                    .as_ref()
                    .map(|p| if flipped { flip_pcurve(p) } else { p.clone() });
                coedges.push(Coedge {
                    edge: eid,
                    sense: if flipped { c.sense.flipped() } else { c.sense },
                    pcurve: pc,
                });
            }
            loops.push(Loop {
                coedges,
                split: l.split,
                internal: l.internal,
            });
        }
        let mut rebuilt = Face {
            id: orig.id,
            surface: orig.surface,
            sense: orig.sense,
            loops,
            domain: kept.domain,
            tolerance: orig.tolerance,
        };

        // Find the single long rail edge on `rebuilt` matching `combined_curve.point_at(0.5)`.
        let comb_mid = combined_curve.point_at(0.5);
        let (long_eid, long_sense) = rebuilt
            .loops
            .iter()
            .flat_map(|l| &l.coedges)
            .filter(|c| c.edge.value() >= first_new_id)
            .filter_map(|c| {
                let e = sink.edges.iter().find(|e| e.id == c.edge)?;
                let epm = sink.curves.get(e.curve.0)?.point_at(0.5);
                Some((epm.distance(comb_mid), c.edge, c.sense))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, eid, sense)| (eid, sense))
            .ok_or(KernelError::Degenerate {
                what: "combined chain rail edge not found in sink",
            })?;

        if m == 1 {
            let (rib_idx, is_a, _, _) = chain_rails[0];
            rail_edge_for_rib.insert((rib_idx, is_a), (long_eid, long_sense));
        } else if closed_loop {
            let long_curve = sink
                .edges
                .iter()
                .find(|e| e.id == long_eid)
                .and_then(|e| sink.curves.get(e.curve.0))
                .cloned()
                .ok_or(KernelError::Degenerate {
                    what: "closed long rail curve missing",
                })?;
            let p_ref = long_curve.point_at(0.5);
            let long_dir = if long_sense == Sense::Forward {
                long_curve.point_at(0.55) - long_curve.point_at(0.45)
            } else {
                long_curve.point_at(0.45) - long_curve.point_at(0.55)
            };
            let mut best_t = 0.0;
            let mut best_d = f64::MAX;
            for i in 0..64 {
                let t = i as f64 / 64.0;
                let d = combined_curve.point_at(t).distance(p_ref);
                if d < best_d {
                    best_d = d;
                    best_t = t;
                }
            }
            let tp = (best_t + 0.01).rem_euclid(1.0);
            let tm = (best_t - 0.01).rem_euclid(1.0);
            let comb_dir = combined_curve.point_at(tp) - combined_curve.point_at(tm);
            if long_dir.dot(comb_dir) < 0.0 {
                chain_rails.reverse();
                for item in &mut chain_rails {
                    item.3 = !item.3;
                }
            }
            let first_start = chain_rails[0]
                .2
                .point_at(if chain_rails[0].3 { 1.0 } else { 0.0 });
            let v0 = sink.vertex_at(first_start);
            let mut sub_coedges = Vec::with_capacity(m);
            let mut cur_v = v0;
            for (k, &(rib_idx, is_a, ref seg_cv, seg_rev)) in chain_rails.iter().enumerate() {
                let next_v = if k + 1 == m {
                    v0
                } else {
                    sink.vertex_at(seg_cv.point_at(if seg_rev { 0.0 } else { 1.0 }))
                };
                let oriented_endpoints = if seg_rev {
                    [next_v, cur_v]
                } else {
                    [cur_v, next_v]
                };
                let sub_eid = sink.push_edge(seg_cv.clone(), oriented_endpoints);
                let sub_sense = if seg_rev {
                    Sense::Reversed
                } else {
                    Sense::Forward
                };
                rail_edge_for_rib.insert((rib_idx, is_a), (sub_eid, sub_sense));
                sub_coedges.push(Coedge {
                    edge: sub_eid,
                    sense: sub_sense,
                    pcurve: None,
                });
                cur_v = next_v;
            }
            if let Some(l) = rebuilt.loops.first_mut() {
                l.coedges = sub_coedges;
            }
        } else {
            // Walk `long_eid` in `long_sense` from `start_v` to `end_v` and thread exact vertices.
            let long_verts = sink
                .edges
                .iter()
                .find(|e| e.id == long_eid)
                .map(|e| e.vertices)
                .ok_or(KernelError::Degenerate {
                    what: "long rail edge missing in sink",
                })?;
            let (start_v, end_v) = if long_sense == Sense::Forward {
                (long_verts[0], long_verts[1])
            } else {
                (long_verts[1], long_verts[0])
            };
            let start_pt = sink
                .point_of(start_v)
                .unwrap_or_else(|| combined_curve.point_at(0.0));
            if combined_curve.point_at(1.0).distance(start_pt)
                < combined_curve.point_at(0.0).distance(start_pt)
            {
                chain_rails.reverse();
                for item in &mut chain_rails {
                    item.3 = !item.3;
                }
            }
            let mut sub_coedges = Vec::with_capacity(m);
            let mut cur_v = start_v;
            for (k, &(rib_idx, is_a, ref seg_cv, seg_rev)) in chain_rails.iter().enumerate() {
                let next_v = if k + 1 == m {
                    end_v
                } else {
                    sink.vertex_at(seg_cv.point_at(if seg_rev { 0.0 } else { 1.0 }))
                };
                let oriented_endpoints = if seg_rev {
                    [next_v, cur_v]
                } else {
                    [cur_v, next_v]
                };
                let sub_eid = sink.push_edge(seg_cv.clone(), oriented_endpoints);
                let sub_sense = if seg_rev {
                    Sense::Reversed
                } else {
                    Sense::Forward
                };
                rail_edge_for_rib.insert((rib_idx, is_a), (sub_eid, sub_sense));
                sub_coedges.push(Coedge {
                    edge: sub_eid,
                    sense: sub_sense,
                    pcurve: None,
                });
                cur_v = next_v;
            }
            for l in &mut rebuilt.loops {
                let mut new_coedges = Vec::with_capacity(l.coedges.len() + m);
                for c in &l.coedges {
                    if c.edge == long_eid {
                        new_coedges.extend(sub_coedges.iter().cloned());
                    } else {
                        new_coedges.push(c.clone());
                    }
                }
                l.coedges = new_coedges;
            }
        }
        ensure_face_pcurves(&sink, &mut rebuilt, tolerance);
        rebuilt_faces.insert(*fid_val, rebuilt);
    }

    let mut ribbon_faces: Vec<Face> = Vec::with_capacity(n_rib);
    let mut end_arcs_to_patch: Vec<(EntityId, EntityId, Point3, Point3)> = Vec::new();
    for (r_idx, rib) in ribbons.iter().enumerate() {
        let n_u = rib.ctrl_a.len();
        let (rail_edge_a, sense_a) =
            *rail_edge_for_rib
                .get(&(r_idx, true))
                .ok_or(KernelError::Degenerate {
                    what: "chain rail edge a not found",
                })?;
        let (rail_edge_b, sense_b) =
            *rail_edge_for_rib
                .get(&(r_idx, false))
                .ok_or(KernelError::Degenerate {
                    what: "chain rail edge b not found",
                })?;

        let ra_verts = sink
            .edges
            .iter()
            .find(|e| e.id == rail_edge_a)
            .map(|e| e.vertices)
            .ok_or(KernelError::Degenerate {
                what: "missing rail_edge_a",
            })?;
        let (va0, va1) = if sink
            .point_of(ra_verts[0])
            .unwrap_or(rib.ctrl_a[0])
            .distance(rib.ctrl_a[0])
            <= sink
                .point_of(ra_verts[1])
                .unwrap_or(rib.ctrl_a[n_u - 1])
                .distance(rib.ctrl_a[0])
        {
            (ra_verts[0], ra_verts[1])
        } else {
            (ra_verts[1], ra_verts[0])
        };
        let rb_verts = sink
            .edges
            .iter()
            .find(|e| e.id == rail_edge_b)
            .map(|e| e.vertices)
            .ok_or(KernelError::Degenerate {
                what: "missing rail_edge_b",
            })?;
        let (vb0, vb1) = if sink
            .point_of(rb_verts[0])
            .unwrap_or(rib.ctrl_b[0])
            .distance(rib.ctrl_b[0])
            <= sink
                .point_of(rb_verts[1])
                .unwrap_or(rib.ctrl_b[n_u - 1])
                .distance(rib.ctrl_b[0])
        {
            (rb_verts[0], rb_verts[1])
        } else {
            (rb_verts[1], rb_verts[0])
        };
        let pa0_snap = sink.point_of(va0).unwrap_or(rib.ctrl_a[0]);
        let pb0_snap = sink.point_of(vb0).unwrap_or(rib.ctrl_b[0]);
        let pa1_snap = sink.point_of(va1).unwrap_or(rib.ctrl_a[n_u - 1]);
        let pb1_snap = sink.point_of(vb1).unwrap_or(rib.ctrl_b[n_u - 1]);

        let mut rib_nurbs_ext = rib.ribbon_nurbs.clone();
        let last_u_rib = rib_nurbs_ext.control.len() - 1;
        let last_v_rib = rib_nurbs_ext.control[0].len() - 1;
        let da0 = pa0_snap - rib_nurbs_ext.control[0][0];
        let db0 = pb0_snap - rib_nurbs_ext.control[0][last_v_rib];
        let da1 = pa1_snap - rib_nurbs_ext.control[last_u_rib][0];
        let db1 = pb1_snap - rib_nurbs_ext.control[last_u_rib][last_v_rib];
        for j in 0..=last_v_rib {
            let frac = j as f64 / last_v_rib as f64;
            rib_nurbs_ext.control[0][j] =
                rib_nurbs_ext.control[0][j] + da0 * (1.0 - frac) + db0 * frac;
            rib_nurbs_ext.control[last_u_rib][j] =
                rib_nurbs_ext.control[last_u_rib][j] + da1 * (1.0 - frac) + db1 * frac;
        }
        let ctrl_mid_0 = rib.ctrl_mid[0] + (da0 + db0) * 0.5;
        let ctrl_mid_1 = rib.ctrl_mid[n_u - 1] + (da1 + db1) * 0.5;
        let end_0_curve = make_cross_section_curve(
            pa0_snap,
            pb0_snap,
            ctrl_mid_0,
            rib.w_mid[0],
            rib.g2_sections.as_ref().map(|s| &s[0]),
        )?;
        let end_1_curve = make_cross_section_curve(
            pa1_snap,
            pb1_snap,
            ctrl_mid_1,
            rib.w_mid[n_u - 1],
            rib.g2_sections.as_ref().map(|s| &s[n_u - 1]),
        )?;

        for side in [
            crate::nurbs_ops::SurfaceSide::LowV,
            crate::nurbs_ops::SurfaceSide::HighV,
        ] {
            extrapolate_surface_if_low_span(&mut rib_nurbs_ext, side, 0.05);
        }
        let (r_du, r_dv) = rib_nurbs_ext.domain();
        let rib_dom = Domain::new(r_du[0], r_du[1], r_dv[0], r_dv[1]);
        let rib_surf_ext = SurfaceDef::Nurbs(Box::new(rib_nurbs_ext));
        use crate::surface_eval::SurfaceEval;
        let v_low = rib_surf_ext
            .closest_point(
                rib.rail_a_curve.point_at(0.5),
                Some(rib_dom),
                tolerance.linear,
            )
            .map_or(r_dv[0], |p| p.v);
        let v_high = rib_surf_ext
            .closest_point(
                rib.rail_b_curve.point_at(0.5),
                Some(rib_dom),
                tolerance.linear,
            )
            .map_or(r_dv[1], |p| p.v);

        let mut get_or_push_cross = |va: EntityId, vb: EntityId, curve: CurveDef| -> EntityId {
            for existing in &sink.edges {
                if existing.vertices == [va, vb] || existing.vertices == [vb, va] {
                    return existing.id;
                }
            }
            sink.push_edge(curve, [va, vb])
        };

        let e_cross_0 = get_or_push_cross(va0, vb0, end_0_curve);
        let e_cross_1 = get_or_push_cross(va1, vb1, end_1_curve);
        if let Some(edge_orig) = body.edge(rib.edge_id) {
            if terminal_verts.contains(&edge_orig.vertices[0]) {
                end_arcs_to_patch.push((edge_orig.vertices[0], e_cross_0, pa0_snap, pb0_snap));
            }
            if terminal_verts.contains(&edge_orig.vertices[1]) {
                end_arcs_to_patch.push((edge_orig.vertices[1], e_cross_1, pa1_snap, pb1_snap));
            }
        }

        let ra_sense = sense_a.flipped();
        let rib_n_mid = rib_surf_ext
            .eval(0.5 * (r_du[0] + r_du[1]), v_low)
            .normal
            .normalized()
            .unwrap_or(rib.n_a_mid);
        let rib_sense = if rib_n_mid.dot(rib.n_a_mid) >= 0.0 {
            Sense::Forward
        } else {
            Sense::Reversed
        };

        let ra_end = if ra_sense == Sense::Forward {
            ra_verts[1]
        } else {
            ra_verts[0]
        };
        let (c_end, vb_end, c_start, vb_start) = if ra_end == va1 {
            (e_cross_1, vb1, e_cross_0, vb0)
        } else {
            (e_cross_0, vb0, e_cross_1, vb1)
        };
        let cross_sense = |eid: EntityId, start_v: EntityId| -> Sense {
            sink.edges
                .iter()
                .find(|e| e.id == eid)
                .map_or(Sense::Forward, |e| {
                    if e.vertices[0] == start_v {
                        Sense::Forward
                    } else {
                        Sense::Reversed
                    }
                })
        };
        let c_end_sense = cross_sense(c_end, ra_end);
        let rb_sense = if rb_verts[0] == vb_end {
            Sense::Forward
        } else {
            let _ = sense_b;
            Sense::Reversed
        };
        let c_start_sense = cross_sense(c_start, vb_start);
        let sref = sink.push_surface(rib_surf_ext);
        let u_p = |v_id: EntityId| -> f64 {
            if v_id == va0 || v_id == vb0 {
                r_du[0]
            } else {
                r_du[1]
            }
        };
        let v_p = |v_id: EntityId| -> f64 {
            if v_id == va0 || v_id == va1 {
                v_low
            } else {
                v_high
            }
        };
        let line_pc = |eid: EntityId| -> Option<cadio_model::PCurve> {
            let e = sink.edges.iter().find(|e| e.id == eid)?;
            Some(cadio_model::PCurve::Line2 {
                from: Point2::new(u_p(e.vertices[0]), v_p(e.vertices[0])),
                to: Point2::new(u_p(e.vertices[1]), v_p(e.vertices[1])),
            })
        };
        let coedges = vec![
            Coedge {
                edge: rail_edge_a,
                sense: ra_sense,
                pcurve: line_pc(rail_edge_a),
            },
            Coedge {
                edge: c_end,
                sense: c_end_sense,
                pcurve: line_pc(c_end),
            },
            Coedge {
                edge: rail_edge_b,
                sense: rb_sense,
                pcurve: line_pc(rail_edge_b),
            },
            Coedge {
                edge: c_start,
                sense: c_start_sense,
                pcurve: line_pc(c_start),
            },
        ];
        ribbon_faces.push(Face {
            id: sink.builder.id(),
            surface: sref,
            sense: rib_sense,
            loops: vec![Loop {
                coedges,
                split: None,
                internal: false,
            }],
            domain: Some(rib_dom),
            tolerance,
        });
    }

    let rebuilt_edge_map: BTreeMap<u64, (EntityId, bool)> = {
        let mut map = BTreeMap::new();
        for orig_e in &body.edges {
            if chain_edge_ids.contains(&orig_e.id.value()) {
                continue;
            }
            let Some(retired_v) = terminal_verts
                .iter()
                .find(|tv| orig_e.vertices.contains(tv))
                .copied()
            else {
                continue;
            };
            let kept_v = if orig_e.vertices[0] == retired_v {
                orig_e.vertices[1]
            } else {
                orig_e.vertices[0]
            };
            for f in rebuilt_faces.values() {
                for c in f.loops.iter().flat_map(|l| &l.coedges) {
                    if c.edge.value() < first_new_id {
                        continue;
                    }
                    if let Some(ce) = sink.edges.iter().find(|e| e.id == c.edge)
                        && ce.vertices.contains(&kept_v)
                        && let Some(new_other) = ce
                            .vertices
                            .iter()
                            .find(|&&v| v != kept_v)
                            .and_then(|&v| sink.point_of(v))
                        && end_arcs_to_patch.iter().any(|&(_, _, pa, pb)| {
                            new_other.distance(pa) <= tolerance.linear * 32.0
                                || new_other.distance(pb) <= tolerance.linear * 32.0
                        })
                    {
                        let same_dir = (orig_e.vertices[0] == kept_v && ce.vertices[0] == kept_v)
                            || (orig_e.vertices[1] == kept_v && ce.vertices[1] == kept_v);
                        map.insert(orig_e.id.value(), (ce.id, !same_dir));
                    }
                }
            }
        }
        map
    };

    let mut occupants = Vec::with_capacity(body.shells.len());
    let mut ribbon_shell = 0usize;
    for (s_idx, shell) in body.shells.iter().enumerate() {
        let mut faces_out = Vec::with_capacity(shell.faces.len() + n_rib);
        for f in &shell.faces {
            if let Some(rebuilt) = rebuilt_faces.get(&f.id.value()) {
                ribbon_shell = s_idx;
                let mut rb = rebuilt.clone();
                let extra_rb = unseam_nurbs_face(&mut sink, &mut rb, tolerance);
                faces_out.push(rb);
                faces_out.extend(extra_rb);
                continue;
            }
            let mut f_cloned = f.clone();
            for (old_e, new_es, other_flipped) in &split_cyl_other_chains {
                for l in &mut f_cloned.loops {
                    let mut nc = Vec::with_capacity(l.coedges.len() + new_es.len());
                    for c in &l.coedges {
                        if c.edge == *old_e {
                            let eff = if *other_flipped {
                                c.sense.flipped()
                            } else {
                                c.sense
                            };
                            match eff {
                                Sense::Forward => {
                                    for &ne in new_es {
                                        nc.push(Coedge {
                                            edge: ne,
                                            sense: Sense::Forward,
                                            pcurve: None,
                                        });
                                    }
                                }
                                Sense::Reversed => {
                                    for &ne in new_es.iter().rev() {
                                        nc.push(Coedge {
                                            edge: ne,
                                            sense: Sense::Reversed,
                                            pcurve: None,
                                        });
                                    }
                                }
                            }
                        } else {
                            nc.push(c.clone());
                        }
                    }
                    l.coedges = nc;
                }
            }
            if !rebuilt_edge_map.is_empty() {
                for l in &mut f_cloned.loops {
                    for c in &mut l.coedges {
                        if let Some(&(new_id, flipped)) = rebuilt_edge_map.get(&c.edge.value()) {
                            c.edge = new_id;
                            if flipped {
                                c.sense = c.sense.flipped();
                            }
                            c.pcurve = None;
                        }
                    }
                }
            }
            for &(_, arc_edge, pa, pb) in &end_arcs_to_patch {
                for l in &mut f_cloned.loops {
                    let n_c = l.coedges.len();
                    let mut patched = Vec::with_capacity(n_c + 1);
                    for ci in 0..n_c {
                        let c = &l.coedges[ci];
                        patched.push(c.clone());
                        let next_c = &l.coedges[(ci + 1) % n_c];
                        let c_end = sink.edges.iter().find(|e| e.id == c.edge).map(|e| {
                            if c.sense == Sense::Forward {
                                e.vertices[1]
                            } else {
                                e.vertices[0]
                            }
                        });
                        let next_start = sink.edges.iter().find(|e| e.id == next_c.edge).map(|e| {
                            if next_c.sense == Sense::Forward {
                                e.vertices[0]
                            } else {
                                e.vertices[1]
                            }
                        });
                        if let (Some(ce), Some(ns)) = (c_end, next_start)
                            && ce != ns
                            && let (Some(p0), Some(p1)) = (sink.point_of(ce), sink.point_of(ns))
                        {
                            if p0.distance(pa) <= tolerance.linear * 32.0
                                && p1.distance(pb) <= tolerance.linear * 32.0
                            {
                                patched.push(Coedge {
                                    edge: arc_edge,
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                            } else if p0.distance(pb) <= tolerance.linear * 32.0
                                && p1.distance(pa) <= tolerance.linear * 32.0
                            {
                                patched.push(Coedge {
                                    edge: arc_edge,
                                    sense: Sense::Reversed,
                                    pcurve: None,
                                });
                            }
                        }
                    }
                    l.coedges = patched;
                }
            }
            ensure_face_pcurves(&sink, &mut f_cloned, tolerance);
            let extra_f = unseam_nurbs_face(&mut sink, &mut f_cloned, tolerance);
            faces_out.push(f_cloned);
            faces_out.extend(extra_f);
        }
        occupants.push(faces_out);
    }
    if let Some(shell) = occupants.get_mut(ribbon_shell) {
        shell.extend(ribbon_faces);
        shell.extend(extra_cyl_faces);
    }

    finalize_blend_body(
        sink,
        occupants,
        &ordered.iter().map(|&(e, _)| e).collect::<Vec<_>>(),
        tolerance,
    )
}

fn blend_two_edge_miter_variable(
    body: &Body,
    ordered: &[(EntityId, bool)],
    laws: &[RadiusLaw],
    chord_width: Option<f64>,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let (e0_id, fwd0) = ordered[0];
    let (e1_id, fwd1) = ordered[1];
    let r0 = solve_ribbon_data(body, e0_id, &laws[0], chord_width, tolerance)?;
    let r1 = solve_ribbon_data(body, e1_id, &laws[1], chord_width, tolerance)?;

    let f0_ids = [r0.face_a.id, r0.face_b.id];
    let f1_ids = [r1.face_a.id, r1.face_b.id];
    let shared_face = f0_ids
        .into_iter()
        .find(|f| f1_ids.contains(f))
        .ok_or_else(|| {
            refuse("two-edge sharp variable corner needs the two edges to bound a common face")
        })?;

    let e0 = body
        .edge(e0_id)
        .ok_or(KernelError::Degenerate { what: "missing e0" })?;
    let v_corner = if fwd0 { e0.vertices[1] } else { e0.vertices[0] };
    let v_corner_pt = body
        .vertex(v_corner)
        .ok_or(KernelError::Degenerate {
            what: "missing v_corner",
        })?
        .point;

    let outer_face_0 = if r0.face_a.id == shared_face {
        r0.face_b.id
    } else {
        r0.face_a.id
    };
    let outer_face_1 = if r1.face_a.id == shared_face {
        r1.face_b.id
    } else {
        r1.face_a.id
    };
    let index = body.index();
    let e_unblended = index
        .edges_of_vertex(v_corner)
        .iter()
        .copied()
        .find(|&eid| {
            eid != e0_id && eid != e1_id && {
                let fs = index.faces_of_edge(eid);
                fs.contains(&outer_face_0) && fs.contains(&outer_face_1)
            }
        })
        .ok_or_else(|| {
            refuse("two-edge sharp variable corner needs an unblended third edge at the vertex")
        })?;

    let r_corner = if fwd0 {
        *r0.radii.last().unwrap_or(&laws[0].eval(1.0))
    } else {
        r0.radii[0]
    };

    let shared_frame = frame_of(body, shared_face)
        .ok_or_else(|| refuse("sharp 2-edge variable corner requires planar shared face"))?;
    let inner_0 = if r0.face_a.id == shared_face {
        &r0.rail_a_curve
    } else {
        &r0.rail_b_curve
    };
    let inner_1 = if r1.face_a.id == shared_face {
        &r1.rail_a_curve
    } else {
        &r1.rail_b_curve
    };
    let outer_0 = if r0.face_a.id == outer_face_0 {
        &r0.rail_a_curve
    } else {
        &r0.rail_b_curve
    };
    let outer_1 = if r1.face_a.id == outer_face_1 {
        &r1.rail_a_curve
    } else {
        &r1.rail_b_curve
    };

    let dir_0 = edge_tangent_at(body, e0_id, !fwd0).unwrap_or_else(|| Vector3::new(1.0, 0.0, 0.0));
    let dir_1 = edge_tangent_at(body, e1_id, fwd1).unwrap_or_else(|| Vector3::new(0.0, 1.0, 0.0));
    let p_in0_end = inner_0.point_at(if fwd0 { 1.0 } else { 0.0 });
    let p_in1_start = inner_1.point_at(if fwd1 { 0.0 } else { 1.0 });
    let p_shared = cross_in_frame(shared_frame, p_in0_end, dir_0, p_in1_start, dir_1)
        .ok_or_else(|| refuse("inner contact rails on shared face do not intersect cleanly"))?;

    let unblended_e = body.edge(e_unblended).ok_or(KernelError::Degenerate {
        what: "missing unblended edge",
    })?;
    let other_v = if unblended_e.vertices[0] == v_corner {
        unblended_e.vertices[1]
    } else {
        unblended_e.vertices[0]
    };
    let other_pt = body
        .vertex(other_v)
        .ok_or(KernelError::Degenerate {
            what: "missing other vertex",
        })?
        .point;
    let unblended_dir = (other_pt - v_corner_pt)
        .normalized()
        .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
    let p_out0_end = outer_0.point_at(if fwd0 { 1.0 } else { 0.0 });
    let p_out1_start = outer_1.point_at(if fwd1 { 0.0 } else { 1.0 });
    let proj_u = 0.5
        * ((p_out0_end - v_corner_pt).dot(unblended_dir)
            + (p_out1_start - v_corner_pt).dot(unblended_dir));
    let p_outer = v_corner_pt + unblended_dir * proj_u.max(r_corner * 0.25);

    let shared_out = find_face(body, shared_face)
        .and_then(|f| body.surface(f.surface).map(|s| (f.sense, s)))
        .and_then(|(sense, s)| match s {
            SurfaceDef::Plane { normal, .. } => {
                let n = if sense == Sense::Forward {
                    *normal
                } else {
                    *normal * -1.0
                };
                n.normalized()
            }
            _ => None,
        })
        .unwrap_or(shared_frame.normal);
    let sign = if r0.convex { -1.0 } else { 1.0 };
    let c_corner = p_shared + shared_out * (sign * r_corner);
    let miter_curve = {
        let d0 = (p_shared - c_corner).normalized().unwrap_or(shared_out);
        let d2 = (p_outer - c_corner).normalized().unwrap_or(shared_out);
        let w = (0.5 * (1.0 + d0.dot(d2))).max(1e-6).sqrt();
        let bis = (d0 + d2).normalized().unwrap_or(d0);
        let mid_ctrl = c_corner + bis * (r_corner / w);
        CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(
                2,
                vec![p_shared, mid_ctrl, p_outer],
                vec![1.0, w, 1.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .map_err(|_| KernelError::Degenerate {
                what: "failed to construct 2-edge variable miter curve",
            })?,
        )
    };

    let clip_ribbon_end = |rib: &RibbonSolved,
                           is_end: bool,
                           p_in: Point3,
                           p_out: Point3|
     -> Result<RibbonSolved, KernelError> {
        let mut qa = rib.qa_pts.clone();
        let mut qb = rib.qb_pts.clone();
        let mut ctr = rib.centers.clone();
        let last = qa.len() - 1;
        let idx = if is_end { last } else { 0 };
        let clip_one = |pts: &mut [Point3], target: Point3, from_end: bool| {
            let far_idx = if from_end { 0 } else { last };
            let dir = (pts[idx] - pts[far_idx])
                .normalized()
                .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
            let s_cut = (target - pts[far_idx]).dot(dir).max(tolerance.linear * 4.0);
            let k_cut = if from_end {
                let mut k_last = 0usize;
                for k in 0..last {
                    if (pts[k] - pts[far_idx]).dot(dir) <= s_cut {
                        k_last = k;
                    }
                }
                k_last.min(last.saturating_sub(1))
            } else {
                let mut k_last = last;
                for k in (1..=last).rev() {
                    if (pts[k] - pts[far_idx]).dot(dir) <= s_cut {
                        k_last = k;
                    }
                }
                k_last.max(1)
            };
            let anchor = pts[k_cut];
            if from_end {
                let denom = (last - k_cut).max(1) as f64;
                for (offset, pt) in pts[k_cut..=last].iter_mut().enumerate() {
                    let u = offset as f64 / denom;
                    *pt = anchor + (target - anchor) * u;
                }
            } else {
                let denom = k_cut.max(1) as f64;
                for (k, pt) in pts[..=k_cut].iter_mut().enumerate() {
                    let u = k as f64 / denom;
                    *pt = target + (anchor - target) * u;
                }
            }
            pts[idx] = target;
        };
        if rib.face_a.id == shared_face {
            clip_one(&mut qa, p_in, is_end);
            clip_one(&mut qb, p_out, is_end);
        } else {
            clip_one(&mut qa, p_out, is_end);
            clip_one(&mut qb, p_in, is_end);
        }
        ctr[idx] = c_corner;
        build_ribbon_from_samples_with_continuity(
            rib.edge_id,
            rib.face_a.clone(),
            rib.face_b.clone(),
            rib.surf_a.clone(),
            rib.surf_b.clone(),
            rib.n_a_mid,
            rib.n_b_mid,
            rib.convex,
            rib.closed,
            rib.p_mid,
            ctr,
            qa,
            qb,
            rib.radii.clone(),
            BlendContinuity::G1Circular,
            tolerance,
        )
    };

    let r0_clipped = clip_ribbon_end(&r0, fwd0, p_shared, p_outer)?;
    let r1_clipped = clip_ribbon_end(&r1, !fwd1, p_shared, p_outer)?;

    assemble_variable_miter_pair(
        body,
        e0_id,
        e1_id,
        fwd0,
        fwd1,
        v_corner,
        e_unblended,
        shared_face,
        outer_face_0,
        outer_face_1,
        p_shared,
        p_outer,
        miter_curve,
        r0_clipped,
        r1_clipped,
        tolerance,
    )
}

#[allow(clippy::too_many_arguments)]
fn assemble_variable_miter_pair(
    body: &Body,
    e0_id: EntityId,
    e1_id: EntityId,
    fwd0: bool,
    fwd1: bool,
    v_corner: EntityId,
    e_unblended: EntityId,
    shared_face: EntityId,
    outer_face_0: EntityId,
    outer_face_1: EntityId,
    p_shared: Point3,
    p_outer: Point3,
    miter_curve: CurveDef,
    r0: RibbonSolved,
    r1: RibbonSolved,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let e0 = body
        .edge(e0_id)
        .ok_or(KernelError::Degenerate { what: "missing e0" })?;
    let e1 = body
        .edge(e1_id)
        .ok_or(KernelError::Degenerate { what: "missing e1" })?;
    let v0_far = if fwd0 { e0.vertices[0] } else { e0.vertices[1] };
    let v1_far = if fwd1 { e1.vertices[1] } else { e1.vertices[0] };

    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        vertices: body
            .vertices
            .iter()
            .filter(|v| v.id != v_corner && v.id != v0_far && v.id != v1_far)
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|e| e.id != e0_id && e.id != e1_id)
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };

    let v_shared = sink.vertex_at(p_shared);
    let v_outer = sink.vertex_at(p_outer);
    let e_miter = sink.push_edge(miter_curve, [v_shared, v_outer]);

    if let Some(eu) = sink.edges.iter_mut().find(|e| e.id == e_unblended) {
        if eu.vertices[0] == v_corner {
            eu.vertices[0] = v_outer;
        } else if eu.vertices[1] == v_corner {
            eu.vertices[1] = v_outer;
        }
        if let (Some(pa), Some(pb)) = (
            sink.vertices
                .iter()
                .find(|v| v.id == eu.vertices[0])
                .map(|v| v.point),
            sink.vertices
                .iter()
                .find(|v| v.id == eu.vertices[1])
                .map(|v| v.point),
        ) {
            let cref = CurveRef(sink.curves.len());
            sink.curves.push(line_between(pa, pb));
            eu.curve = cref;
        }
    }

    let shared_far_to_near = |old_eid: EntityId, old_far_v: EntityId| -> bool {
        let Some(old_e) = body.edge(old_eid) else {
            return false;
        };
        let Some(sf) = find_face(body, shared_face) else {
            return false;
        };
        let Some(c) = sf
            .loops
            .iter()
            .flat_map(|l| &l.coedges)
            .find(|c| c.edge == old_eid)
        else {
            return false;
        };
        let (s, _) = directed(old_e, c.sense);
        s == old_far_v
    };
    let s0_far_to_near = shared_far_to_near(e0_id, v0_far);
    let s1_far_to_near = shared_far_to_near(e1_id, v1_far);

    let push_rib_rails_and_face =
        |sink: &mut Sink,
         rib: &RibbonSolved,
         at_end_is_corner: bool,
         shared_ftn: bool|
         -> Result<(Face, EntityId, EntityId, EntityId, Point3, Point3), KernelError> {
            let n_u = rib.ctrl_a.len();
            let va0 = sink.vertex_at(rib.ctrl_a[0]);
            let va1 = sink.vertex_at(rib.ctrl_a[n_u - 1]);
            let vb0 = sink.vertex_at(rib.ctrl_b[0]);
            let vb1 = sink.vertex_at(rib.ctrl_b[n_u - 1]);
            let e_ra = sink.push_edge(rib.rail_a_curve.clone(), [va0, va1]);
            let e_rb = sink.push_edge(rib.rail_b_curve.clone(), [vb0, vb1]);
            let far_u = if at_end_is_corner { 0 } else { n_u - 1 };
            let (vf_a, vf_b) = if at_end_is_corner {
                (va0, vb0)
            } else {
                (va1, vb1)
            };
            let far_curve = CurveDef::Nurbs(
                cadio_model::NurbsCurve::new(
                    2,
                    vec![rib.ctrl_a[far_u], rib.ctrl_mid[far_u], rib.ctrl_b[far_u]],
                    vec![1.0, rib.w_mid[far_u], 1.0],
                    vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                )
                .map_err(|_| KernelError::Degenerate {
                    what: "failed to construct far cross arc",
                })?,
            );
            let e_far = sink.push_edge(far_curve, [vf_a, vf_b]);

            let mut rib_nurbs_ext = rib.ribbon_nurbs.clone();
            for side in [
                crate::nurbs_ops::SurfaceSide::LowU,
                crate::nurbs_ops::SurfaceSide::HighU,
                crate::nurbs_ops::SurfaceSide::LowV,
                crate::nurbs_ops::SurfaceSide::HighV,
            ] {
                extrapolate_surface_if_low_span(&mut rib_nurbs_ext, side, 0.05);
            }
            let (r_du, r_dv) = rib_nurbs_ext.domain();
            let rib_dom = Domain::new(r_du[0], r_du[1], r_dv[0], r_dv[1]);
            let rib_surf_ext = SurfaceDef::Nurbs(Box::new(rib_nurbs_ext));
            use crate::surface_eval::SurfaceEval;
            let rib_n_mid = rib_surf_ext
                .eval(0.5 * (r_du[0] + r_du[1]), 0.5 * (r_dv[0] + r_dv[1]))
                .normal;
            let rib_sense = if rib_n_mid.dot(rib.n_a_mid) >= 0.0 {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            let sref = sink.push_surface(rib_surf_ext);

            let a_is_shared = rib.face_a.id == shared_face;
            let (e_shared, e_outer) = if a_is_shared {
                (e_ra, e_rb)
            } else {
                (e_rb, e_ra)
            };
            let far_to_corner_sense = if at_end_is_corner {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            let corner_to_far_sense = far_to_corner_sense.flipped();
            let coedges = if shared_ftn {
                // shared_face walks shared_rail far->corner, so rib_face walks it corner->far.
                vec![
                    Coedge {
                        edge: e_shared,
                        sense: corner_to_far_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: e_far,
                        sense: if a_is_shared {
                            Sense::Forward
                        } else {
                            Sense::Reversed
                        },
                        pcurve: None,
                    },
                    Coedge {
                        edge: e_outer,
                        sense: far_to_corner_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: e_miter,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ]
            } else {
                // shared_face walks shared_rail corner->far, so rib_face walks it far->corner.
                vec![
                    Coedge {
                        edge: e_shared,
                        sense: far_to_corner_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: e_miter,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: e_outer,
                        sense: corner_to_far_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: e_far,
                        sense: if a_is_shared {
                            Sense::Reversed
                        } else {
                            Sense::Forward
                        },
                        pcurve: None,
                    },
                ]
            };
            let rib_face = Face {
                id: sink.builder.id(),
                surface: sref,
                sense: rib_sense,
                loops: vec![Loop {
                    coedges,
                    split: None,
                    internal: false,
                }],
                domain: Some(rib_dom),
                tolerance,
            };
            Ok((
                rib_face,
                e_ra,
                e_rb,
                e_far,
                rib.ctrl_a[far_u],
                rib.ctrl_b[far_u],
            ))
        };

    let (rib_face_0, ra0, rb0, e_far_0, pa_far_0, pb_far_0) =
        push_rib_rails_and_face(&mut sink, &r0, fwd0, s0_far_to_near)?;
    let (rib_face_1, ra1, rb1, e_far_1, pa_far_1, pb_far_1) =
        push_rib_rails_and_face(&mut sink, &r1, !fwd1, s1_far_to_near)?;

    let replace_chain_coedges = |sink: &mut Sink,
                                 face: &mut Face,
                                 old_e: EntityId,
                                 new_e: EntityId,
                                 old_far_v: EntityId,
                                 far_pt: Point3,
                                 near_pt: Point3| {
        let new_verts = sink
            .edges
            .iter()
            .find(|e| e.id == new_e)
            .map(|e| e.vertices)
            .unwrap_or([v_shared, v_shared]);
        for l in &mut face.loops {
            let mut out_c = Vec::with_capacity(l.coedges.len());
            for c in &l.coedges {
                if c.edge == old_e {
                    let old_edge = body.edge(old_e).unwrap();
                    let (old_s, _) = directed(old_edge, c.sense);
                    let starts_at_far = old_s == old_far_v;
                    let target_start_pt = if starts_at_far { far_pt } else { near_pt };
                    let p0 = sink.point_of(new_verts[0]).unwrap_or(far_pt);
                    let p1 = sink.point_of(new_verts[1]).unwrap_or(near_pt);
                    let sense = if p0.distance(target_start_pt) <= p1.distance(target_start_pt) {
                        Sense::Forward
                    } else {
                        Sense::Reversed
                    };
                    out_c.push(Coedge {
                        edge: new_e,
                        sense,
                        pcurve: None,
                    });
                } else {
                    out_c.push(c.clone());
                }
            }
            l.coedges = out_c;
        }
        let v_far_new = sink.vertex_at(far_pt);
        for l in &mut face.loops {
            for c in &l.coedges {
                if let Some(ei) = sink.edges.iter().position(|e| e.id == c.edge) {
                    let mut upd = false;
                    for v in &mut sink.edges[ei].vertices {
                        if *v == old_far_v {
                            *v = v_far_new;
                            upd = true;
                        }
                    }
                    if upd {
                        let [ev0, ev1] = sink.edges[ei].vertices;
                        if let (Some(p0), Some(p1)) = (sink.point_of(ev0), sink.point_of(ev1)) {
                            let cref = CurveRef(sink.curves.len());
                            sink.curves.push(line_between(p0, p1));
                            sink.edges[ei].curve = cref;
                        }
                    }
                }
            }
        }
    };

    let (e0_shared_rail, e0_outer_rail) = if r0.face_a.id == shared_face {
        (ra0, rb0)
    } else {
        (rb0, ra0)
    };
    let (e1_shared_rail, e1_outer_rail) = if r1.face_a.id == shared_face {
        (ra1, rb1)
    } else {
        (rb1, ra1)
    };
    let (pa_far0_shared, pa_far0_outer) = if r0.face_a.id == shared_face {
        (pa_far_0, pb_far_0)
    } else {
        (pb_far_0, pa_far_0)
    };
    let (pa_far1_shared, pa_far1_outer) = if r1.face_a.id == shared_face {
        (pa_far_1, pb_far_1)
    } else {
        (pb_far_1, pa_far_1)
    };

    let mut occupants = Vec::with_capacity(body.shells.len());
    let mut rib_shell = 0usize;
    for (s_idx, shell) in body.shells.iter().enumerate() {
        let mut out_faces = shell.faces.clone();
        // Pass 1: update shared and outer faces first so `sink.edges` has the shortened far-end edges.
        for fc in &mut out_faces {
            if fc.id == shared_face {
                rib_shell = s_idx;
                replace_chain_coedges(
                    &mut sink,
                    fc,
                    e0_id,
                    e0_shared_rail,
                    v0_far,
                    pa_far0_shared,
                    p_shared,
                );
                replace_chain_coedges(
                    &mut sink,
                    fc,
                    e1_id,
                    e1_shared_rail,
                    v1_far,
                    pa_far1_shared,
                    p_shared,
                );
            } else if fc.id == outer_face_0 {
                replace_chain_coedges(
                    &mut sink,
                    fc,
                    e0_id,
                    e0_outer_rail,
                    v0_far,
                    pa_far0_outer,
                    p_outer,
                );
            } else if fc.id == outer_face_1 {
                replace_chain_coedges(
                    &mut sink,
                    fc,
                    e1_id,
                    e1_outer_rail,
                    v1_far,
                    pa_far1_outer,
                    p_outer,
                );
            }
        }
        // Pass 2: patch open gaps on remaining end-cap faces now that `sink.edges` reflects Pass 1.
        for fc in &mut out_faces {
            if fc.id == shared_face || fc.id == outer_face_0 || fc.id == outer_face_1 {
                continue;
            }
            for (arc_edge, pa, pb) in [(e_far_0, pa_far_0, pb_far_0), (e_far_1, pa_far_1, pb_far_1)]
            {
                for l in &mut fc.loops {
                    let n_c = l.coedges.len();
                    let mut patched = Vec::with_capacity(n_c + 1);
                    for ci in 0..n_c {
                        let c = &l.coedges[ci];
                        patched.push(c.clone());
                        let next_c = &l.coedges[(ci + 1) % n_c];
                        let c_end = sink.edges.iter().find(|e| e.id == c.edge).map(|e| {
                            if c.sense == Sense::Forward {
                                e.vertices[1]
                            } else {
                                e.vertices[0]
                            }
                        });
                        let next_start = sink.edges.iter().find(|e| e.id == next_c.edge).map(|e| {
                            if next_c.sense == Sense::Forward {
                                e.vertices[0]
                            } else {
                                e.vertices[1]
                            }
                        });
                        if let (Some(ce), Some(ns)) = (c_end, next_start)
                            && ce != ns
                            && let (Some(p0), Some(p1)) = (sink.point_of(ce), sink.point_of(ns))
                        {
                            if p0.distance(pa) <= tolerance.linear * 32.0
                                && p1.distance(pb) <= tolerance.linear * 32.0
                            {
                                patched.push(Coedge {
                                    edge: arc_edge,
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                            } else if p0.distance(pb) <= tolerance.linear * 32.0
                                && p1.distance(pa) <= tolerance.linear * 32.0
                            {
                                patched.push(Coedge {
                                    edge: arc_edge,
                                    sense: Sense::Reversed,
                                    pcurve: None,
                                });
                            }
                        }
                    }
                    l.coedges = patched;
                }
            }
        }
        occupants.push(out_faces);
    }
    if let Some(shell) = occupants.get_mut(rib_shell) {
        shell.push(rib_face_0);
        shell.push(rib_face_1);
    }
    for shell in &mut occupants {
        for f in shell.iter_mut() {
            if matches!(
                sink.surfaces.get(f.surface.0),
                Some(SurfaceDef::Plane { .. })
            ) {
                for l in &mut f.loops {
                    for c in &mut l.coedges {
                        c.pcurve = None;
                    }
                }
            }
        }
    }
    finalize_blend_body(sink, occupants, &[e0_id, e1_id], tolerance)
}

fn blend_variable_corner_component(
    body: &Body,
    comp_edges: &[EntityId],
    v_edges: &BTreeMap<u64, Vec<EntityId>>,
    law: &RadiusLaw,
    chord_width: Option<f64>,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let mut corner_r: BTreeMap<u64, f64> = BTreeMap::new();
    let index = body.index();
    for (&vid, inc) in v_edges {
        if inc.len() < 3 {
            continue;
        }
        let mut radii = Vec::with_capacity(inc.len());
        for &eid in inc {
            let e = body.edge(eid).ok_or(KernelError::Degenerate {
                what: "missing corner edge",
            })?;
            let r_edge = if let Some(w) = chord_width {
                constant_chordal_radius_for_edge(body, &index, eid, w, tolerance)
                    .unwrap_or_else(|| law.representative())
            } else {
                let s = if e.vertices[0].value() == vid {
                    0.0
                } else {
                    1.0
                };
                law.eval(s)
            };
            radii.push(r_edge);
        }
        let r0 = radii[0];
        if !radii
            .iter()
            .all(|&r| (r - r0).abs() <= tolerance.linear * 64.0)
        {
            return Err(refuse(
                "incident edges meeting at an N >= 3 corner must evaluate to a matching corner radius",
            ));
        }
        corner_r.insert(vid, r0);
    }

    let (&_first_corner_vid, &r_corner) = corner_r
        .iter()
        .next()
        .ok_or_else(|| refuse("variable corner component has no shared corner vertex"))?;
    let mut plans = Vec::with_capacity(comp_edges.len());
    for &eid in comp_edges {
        plans.push(plan_of(
            body,
            &index,
            eid,
            Shape::Fillet(r_corner),
            tolerance,
        )?);
    }
    let mut base = ruled(body, &index, &plans, Shape::Fillet(r_corner), tolerance)?;
    if matches!(law, RadiusLaw::Constant(_)) || chord_width.is_some() {
        return Ok(base);
    }

    for &eid in comp_edges {
        let Some(orig_edge) = body.edge(eid) else {
            continue;
        };
        let v0 = orig_edge.vertices[0];
        let v1 = orig_edge.vertices[1];
        let r_start = corner_r
            .get(&v0.value())
            .copied()
            .unwrap_or_else(|| law.eval(0.0));
        let r_end = corner_r
            .get(&v1.value())
            .copied()
            .unwrap_or_else(|| law.eval(1.0));
        if (r_start - r_end).abs() <= tolerance.linear * 32.0 {
            continue;
        }
        let free_at_0 = v_edges.get(&v0.value()).map_or(0, Vec::len) == 1;
        let free_at_1 = v_edges.get(&v1.value()).map_or(0, Vec::len) == 1;
        if !(free_at_0 ^ free_at_1) {
            continue;
        }
        let p0 = body.vertex(v0).map(|v| v.point);
        let p1 = body.vertex(v1).map(|v| v.point);
        if let (Some(p0), Some(p1)) = (p0, p1) {
            let free_pt = if free_at_0 { p0 } else { p1 };
            let r_free = if free_at_0 { r_start } else { r_end };
            let dir = (p1 - p0)
                .normalized()
                .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            let faces = index.faces_of_edge(eid);
            if faces.len() == 2
                && let (Some(fa), Some(fb)) = (find_face(body, faces[0]), find_face(body, faces[1]))
                && let (
                    Some(SurfaceDef::Plane { normal: na, .. }),
                    Some(SurfaceDef::Plane { normal: nb, .. }),
                ) = (body.surface(fa.surface), body.surface(fb.surface))
            {
                let na_u = (if fa.sense == Sense::Forward {
                    *na
                } else {
                    *na * -1.0
                })
                .normalized();
                let nb_u = (if fb.sense == Sense::Forward {
                    *nb
                } else {
                    *nb * -1.0
                })
                .normalized();
                if let (Some(na_u), Some(nb_u)) = (na_u, nb_u) {
                    let in_a = inward_of(body, fa, na_u, dir, p0, p1);
                    let in_b = inward_of(body, fb, nb_u, dir, p0, p1);
                    if let (Some(in_a), Some(in_b)) = (in_a, in_b) {
                        let old_c = free_pt + (in_a + in_b) * r_corner;
                        let old_qa = free_pt + in_a * r_corner;
                        let old_qb = free_pt + in_b * r_corner;
                        let new_c = free_pt + (in_a + in_b) * r_free;
                        let new_qa = free_pt + in_a * r_free;
                        let new_qb = free_pt + in_b * r_free;
                        if let Ok(updated) = morph_corner_strip_far_end(
                            &base.body, old_c, old_qa, old_qb, new_c, new_qa, new_qb, r_free,
                            r_corner, tolerance,
                        ) {
                            base.body = updated;
                        }
                    }
                }
            }
        }
    }
    Ok(base)
}

#[allow(clippy::too_many_arguments)]
fn morph_corner_strip_far_end(
    body: &Body,
    old_c: Point3,
    old_qa: Point3,
    old_qb: Point3,
    new_c: Point3,
    new_qa: Point3,
    new_qb: Point3,
    r_free: f64,
    r_corner: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let mut out = body.clone();
    let reach = tolerance.linear * 32.0;
    let va_id = out
        .vertices
        .iter()
        .find(|v| v.point.distance(old_qa) <= reach)
        .map(|v| v.id)
        .ok_or(KernelError::Degenerate {
            what: "missing far vertex a",
        })?;
    let vb_id = out
        .vertices
        .iter()
        .find(|v| v.point.distance(old_qb) <= reach)
        .map(|v| v.id)
        .ok_or(KernelError::Degenerate {
            what: "missing far vertex b",
        })?;
    for v in &mut out.vertices {
        if v.id == va_id {
            v.point = new_qa;
        } else if v.id == vb_id {
            v.point = new_qb;
        }
    }
    let strip_idx = out
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .position(|f| {
            matches!(out.surface(f.surface), Some(SurfaceDef::Cylinder { .. }))
                && f.loops.iter().flat_map(|l| &l.coedges).any(|c| {
                    out.edge(c.edge)
                        .is_some_and(|e| e.vertices.contains(&va_id) && e.vertices.contains(&vb_id))
                })
        })
        .ok_or(KernelError::Degenerate {
            what: "strip cylinder not found",
        })?;
    let strip_face = out.shells[0].faces[strip_idx].clone();
    let far_arc_eid = strip_face
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge)
        .find(|&eid| {
            out.edge(eid)
                .is_some_and(|e| e.vertices.contains(&va_id) && e.vertices.contains(&vb_id))
        })
        .ok_or(KernelError::Degenerate {
            what: "far cross arc missing",
        })?;
    let cyl_axis = match out.surface(strip_face.surface) {
        Some(SurfaceDef::Cylinder { axis, .. }) => *axis,
        _ => Vector3::new(0.0, 0.0, 1.0),
    };
    if let Some(arc_c) = arc_between(new_c, cyl_axis, r_free, new_qa, new_qb)
        && let Some(edge_slot) = out.edges.iter_mut().find(|e| e.id == far_arc_eid)
    {
        let swapped = edge_slot.vertices[0] != va_id;
        let final_c = if swapped {
            arc_between(new_c, cyl_axis, r_free, new_qb, new_qa).unwrap_or(arc_c)
        } else {
            arc_c
        };
        let cref = edge_slot.curve;
        out.curves[cref.0] = final_c;
    }
    let mut corner_arc_eid = None;
    for c in &strip_face.loops[0].coedges {
        let Some(e) = out.edge(c.edge).cloned() else {
            continue;
        };
        if e.id != far_arc_eid && !e.vertices.contains(&va_id) && !e.vertices.contains(&vb_id) {
            corner_arc_eid = Some(e.id);
        }
    }
    for e_idx in 0..out.edges.len() {
        let eid = out.edges[e_idx].id;
        if eid == far_arc_eid {
            continue;
        }
        let vs = out.edges[e_idx].vertices;
        if (vs.contains(&va_id) || vs.contains(&vb_id))
            && let (Some(pa), Some(pb)) = (
                out.vertex(vs[0]).map(|v| v.point),
                out.vertex(vs[1]).map(|v| v.point),
            )
            && matches!(
                out.curve(out.edges[e_idx].curve),
                Some(CurveDef::Line { .. })
            )
        {
            let cref = out.edges[e_idx].curve;
            out.curves[cref.0] = line_between(pa, pb);
        }
    }
    let corner_e =
        corner_arc_eid
            .and_then(|id| out.edge(id).cloned())
            .ok_or(KernelError::Degenerate {
                what: "corner arc missing",
            })?;
    let ca_pt = out.vertex(corner_e.vertices[0]).unwrap().point;
    let cb_pt = out.vertex(corner_e.vertices[1]).unwrap().point;
    let (ca, cb) = if ca_pt.distance(new_qa) <= ca_pt.distance(new_qb) {
        (ca_pt, cb_pt)
    } else {
        (cb_pt, ca_pt)
    };
    let c_corner_proj = ca + (old_c - old_qa);
    let corner_mid = {
        let d0 = (ca - c_corner_proj)
            .normalized()
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        let d2 = (cb - c_corner_proj)
            .normalized()
            .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
        let w = (0.5 * (1.0 + d0.dot(d2))).max(1e-6).sqrt();
        let bis = (d0 + d2).normalized().unwrap_or(d0);
        (c_corner_proj + bis * (r_corner / w), w)
    };
    let far_mid = {
        let d0 = (new_qa - new_c)
            .normalized()
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        let d2 = (new_qb - new_c)
            .normalized()
            .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
        let w = (0.5 * (1.0 + d0.dot(d2))).max(1e-6).sqrt();
        let bis = (d0 + d2).normalized().unwrap_or(d0);
        (new_c + bis * (r_free / w), w)
    };
    let mut canal = NurbsSurface::new(
        1,
        2,
        vec![vec![new_qa, far_mid.0, new_qb], vec![ca, corner_mid.0, cb]],
        vec![vec![1.0, far_mid.1, 1.0], vec![1.0, corner_mid.1, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .map_err(|_| KernelError::Degenerate {
        what: "canal NURBS strip failed",
    })?;
    for side in [
        crate::nurbs_ops::SurfaceSide::LowU,
        crate::nurbs_ops::SurfaceSide::HighU,
        crate::nurbs_ops::SurfaceSide::LowV,
        crate::nurbs_ops::SurfaceSide::HighV,
    ] {
        extrapolate_surface_if_low_span(&mut canal, side, 0.02);
    }
    use crate::surface_eval::SurfaceEval;
    let (du, dv) = canal.domain();
    let sref = SurfaceRef(out.surfaces.len());
    let sdef = SurfaceDef::Nurbs(Box::new(canal));
    let n_eval = sdef
        .eval(0.5 * (du[0] + du[1]), 0.5 * (dv[0] + dv[1]))
        .normal;
    let n_orig = (far_mid.0 - new_c).normalized().unwrap_or(n_eval);
    let sense = if n_eval.dot(n_orig) >= 0.0 {
        strip_face.sense
    } else {
        strip_face.sense.flipped()
    };
    out.surfaces.push(sdef);
    out.shells[0].faces[strip_idx].surface = sref;
    out.shells[0].faces[strip_idx].sense = sense;
    out.shells[0].faces[strip_idx].domain = Some(Domain::new(du[0], du[1], dv[0], dv[1]));
    for c in &mut out.shells[0].faces[strip_idx].loops[0].coedges {
        c.pcurve = None;
    }
    crate::pcurve::fill_pcurves(&mut out);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(out)
}

fn finalize_blend_body(
    mut sink: Sink,
    occupants: Vec<Vec<Face>>,
    deleted_edges: &[EntityId],
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let mut gone: Vec<EntityId> = Vec::new();
    let live: BTreeSet<u64> = occupants
        .iter()
        .flatten()
        .flat_map(|f| f.loops.iter())
        .flat_map(|l| l.coedges.iter())
        .map(|c| c.edge.value())
        .collect();
    sink.edges.retain(|e| {
        if live.contains(&e.id.value()) {
            true
        } else {
            gone.push(e.id);
            false
        }
    });
    let live_v: BTreeSet<u64> = sink
        .edges
        .iter()
        .flat_map(|e| e.vertices.into_iter())
        .map(|v| v.value())
        .collect();
    sink.vertices.retain(|v| live_v.contains(&v.id.value()));
    let mut journal = sink.builder.take_journal().unwrap_or_default();
    for &eid in deleted_edges {
        journal.deleted(eid);
    }
    for e in gone {
        journal.deleted(e);
    }
    let body_id = sink.builder.id();
    let mut out = Body {
        id: body_id,
        kind: BodyKind::Solid,
        sweep: None,
        shells: occupants.into_iter().map(|faces| Shell { faces }).collect(),
        edges: sink.edges,
        vertices: sink.vertices,
        surfaces: sink.surfaces,
        curves: sink.curves,
        tolerance,
    };
    wind_outward(&mut out);
    crate::pcurve::fill_pcurves(&mut out);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(BlendResult { body: out, journal })
}

fn vertex_setback_blend(
    body: &Body,
    vertex: EntityId,
    radius: f64,
    setback: f64,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    use crate::surface_eval::SurfaceEval;
    let index = body.index();
    let v_pt = body
        .vertex(vertex)
        .ok_or(KernelError::Degenerate {
            what: "vertex setback blend names a vertex this body does not have",
        })?
        .point;
    let inc = index.edges_of_vertex(vertex);
    let n = inc.len();
    if n < 3 {
        return Err(refuse(
            "vertex setback blend requires at least 3 incident edges at the vertex",
        ));
    }

    // Order the N incident edges cyclically around `vertex` so `face_i` lies between `edge_i` and `edge_{(i+1)%N}`.
    let mut ordered_edges: Vec<EntityId> = Vec::with_capacity(n);
    let mut ordered_faces: Vec<EntityId> = Vec::with_capacity(n);
    let mut used_edges: BTreeSet<u64> = BTreeSet::new();
    let e0 = inc[0];
    let f0_list = index.faces_of_edge(e0);
    if f0_list.len() != 2 {
        return Err(refuse("vertex setback incident edge must bound 2 faces"));
    }
    let mut cur_e = e0;
    let mut cur_f = f0_list[0];
    for _ in 0..n {
        used_edges.insert(cur_e.value());
        ordered_edges.push(cur_e);
        ordered_faces.push(cur_f);
        let next_e = inc.iter().copied().find(|&eid| {
            !used_edges.contains(&eid.value()) && index.faces_of_edge(eid).contains(&cur_f)
        });
        let Some(ne) = next_e else {
            break;
        };
        let nf_list = index.faces_of_edge(ne);
        let Some(&nf) = nf_list.iter().find(|&&fid| fid != cur_f) else {
            return Err(refuse("vertex setback face walk is non-manifold"));
        };
        cur_e = ne;
        cur_f = nf;
    }
    if ordered_edges.len() != n {
        return Err(refuse(
            "incident edges at vertex do not form a single cycle",
        ));
    }

    struct ArmData {
        far_v: EntityId,
        dir_away: Vector3,
        q_left: Point3,
        q_right: Point3,
        c_stop: Point3,
        w_stop: f64,
        b_left: Point3,
        b_right: Point3,
        mid_far: Point3,
        w_far: f64,
        n_left: Vector3,
    }

    let mut arms: Vec<ArmData> = Vec::with_capacity(n);
    for i in 0..n {
        let eid = ordered_edges[i];
        let f_left_id = ordered_faces[(i + n - 1) % n];
        let f_right_id = ordered_faces[i];
        let edge = body.edge(eid).ok_or(KernelError::Degenerate {
            what: "missing incident edge",
        })?;
        let far_v = if edge.vertices[0] == vertex {
            edge.vertices[1]
        } else {
            edge.vertices[0]
        };
        let far_pt = body
            .vertex(far_v)
            .ok_or(KernelError::Degenerate {
                what: "missing far vertex",
            })?
            .point;
        let len = v_pt.distance(far_pt);
        if setback >= len - tolerance.linear * 4.0 {
            return Err(refuse(format!(
                "vertex setback {setback} exceeds Edge({}) length {len}",
                eid.value()
            )));
        }
        let dir_away = (far_pt - v_pt)
            .normalized()
            .ok_or(KernelError::Degenerate {
                what: "degenerate incident edge",
            })?;
        let p_stop = v_pt + dir_away * setback;

        let f_left = find_face(body, f_left_id).ok_or(KernelError::Degenerate {
            what: "missing left face",
        })?;
        let f_right = find_face(body, f_right_id).ok_or(KernelError::Degenerate {
            what: "missing right face",
        })?;
        let s_left = body
            .surface(f_left.surface)
            .ok_or(KernelError::Degenerate {
                what: "missing left surface",
            })?;
        let s_right = body
            .surface(f_right.surface)
            .ok_or(KernelError::Degenerate {
                what: "missing right surface",
            })?;

        let n_left = s_left
            .closest_point(p_stop, f_left.domain, tolerance.linear)
            .and_then(|pr| outward_normal_at(s_left, f_left.sense, pr.u, pr.v))
            .ok_or_else(|| refuse("degenerate normal on left face"))?;
        let n_right = s_right
            .closest_point(p_stop, f_right.domain, tolerance.linear)
            .and_then(|pr| outward_normal_at(s_right, f_right.sense, pr.u, pr.v))
            .ok_or_else(|| refuse("degenerate normal on right face"))?;
        let in_left = inward_of(body, f_left, n_left, dir_away, v_pt, far_pt)
            .ok_or_else(|| refuse("inward direction failed on left face"))?;
        let convex = in_left.dot(n_right) < 0.0;
        let sign = if convex { -1.0 } else { 1.0 };

        let solve_at = |pk: Point3| -> Result<(Point3, Point3, Point3), KernelError> {
            let mut c = solve3([
                [
                    n_left.x,
                    n_left.y,
                    n_left.z,
                    n_left.dot(Vector3::from(pk)) + sign * radius,
                ],
                [
                    n_right.x,
                    n_right.y,
                    n_right.z,
                    n_right.dot(Vector3::from(pk)) + sign * radius,
                ],
                [
                    dir_away.x,
                    dir_away.y,
                    dir_away.z,
                    dir_away.dot(Vector3::from(pk)),
                ],
            ])
            .ok_or_else(|| refuse("singular rolling-ball station in vertex setback"))?;
            let mut ql = pk;
            let mut qr = pk;
            for _ in 0..16 {
                let pl = s_left
                    .closest_point(c, None, tolerance.linear * 0.01)
                    .ok_or_else(|| refuse("closest_point failed on left face"))?;
                let pr = s_right
                    .closest_point(c, None, tolerance.linear * 0.01)
                    .ok_or_else(|| refuse("closest_point failed on right face"))?;
                let nl = outward_normal_at(s_left, f_left.sense, pl.u, pl.v).unwrap_or(n_left);
                let nr = outward_normal_at(s_right, f_right.sense, pr.u, pr.v).unwrap_or(n_right);
                ql = pl.point;
                qr = pr.point;
                let f0 = (c - ql).dot(nl) - sign * radius;
                let f1 = (c - qr).dot(nr) - sign * radius;
                let f2 = (c - pk).dot(dir_away);
                if f0.abs().max(f1.abs()).max(f2.abs()) <= tolerance.linear * 1e-2 {
                    break;
                }
                if let Some(dc) = solve3([
                    [nl.x, nl.y, nl.z, -f0],
                    [nr.x, nr.y, nr.z, -f1],
                    [dir_away.x, dir_away.y, dir_away.z, -f2],
                ]) {
                    c = c + Vector3::from(dc);
                } else {
                    break;
                }
            }
            Ok((c, ql, qr))
        };

        let (c_stop, q_left, q_right) = solve_at(p_stop)?;
        let (_c_far, q_far_left, q_far_right) = solve_at(far_pt)?;

        // Intersect the rail directions at `far_v` with the non-blended edges bounding `f_left` and `f_right` at `far_v`.
        let intersect_far_edge = |f_id: EntityId, q_stop: Point3, q_far: Point3| -> Point3 {
            let far_other_edge = index
                .edges_of_vertex(far_v)
                .iter()
                .copied()
                .find(|&other_eid| {
                    other_eid != eid && index.faces_of_edge(other_eid).contains(&f_id)
                });
            if let Some(oe_id) = far_other_edge
                && let Some(oe) = body.edge(oe_id)
                && let Some(frame) = frame_of(body, f_id)
            {
                let ov = if oe.vertices[0] == far_v {
                    oe.vertices[1]
                } else {
                    oe.vertices[0]
                };
                if let Some(ov_pt) = body.vertex(ov).map(|v| v.point)
                    && let Some(oe_dir) = (ov_pt - far_pt).normalized()
                    && let Some(rail_dir) = (q_far - q_stop).normalized()
                    && let Some(hit) = cross_in_frame(frame, q_far, rail_dir, far_pt, oe_dir)
                {
                    return hit;
                }
            }
            q_far
        };
        let b_left = intersect_far_edge(f_left_id, q_left, q_far_left);
        let b_right = intersect_far_edge(f_right_id, q_right, q_far_right);

        let d0 = (q_left - c_stop).normalized().unwrap_or(n_left);
        let d2 = (q_right - c_stop).normalized().unwrap_or(n_right);
        let w_stop = (0.5 * (1.0 + d0.dot(d2))).max(1e-6).sqrt();
        // `b_left` and `b_right` lie on the base/far face, whose two edges at `far_v` are tangent
        // to the far-end conic at `b_left` and `b_right` and intersect at `far_pt`.
        let mid_far = far_pt;
        let w_far = w_stop;

        arms.push(ArmData {
            far_v,
            dir_away,
            q_left,
            q_right,
            c_stop,
            w_stop,
            b_left,
            b_right,
            mid_far,
            w_far,
            n_left,
        });
    }

    // Build the 2N-edge closed setback loop + 2N inward tangents and call `fill_n_sided_patch`.
    let mut loop_curves: Vec<cadio_model::NurbsCurve> = Vec::with_capacity(2 * n);
    let mut loop_tangents: Vec<Vector3> = Vec::with_capacity(2 * n);
    for i in 0..n {
        let arm = &arms[i];
        let next_arm = &arms[(i + 1) % n];
        let d0 = (arm.q_left - arm.c_stop).normalized().unwrap_or(arm.n_left);
        let d2 = (arm.q_right - arm.c_stop)
            .normalized()
            .unwrap_or(arm.n_left);
        let bis = (d0 + d2).normalized().unwrap_or(d0);
        let r_stop = arm.q_left.distance(arm.c_stop).max(tolerance.linear);
        let mid_ctrl = arm.c_stop + bis * (r_stop / arm.w_stop);
        let k_stop = (2.0 * arm.w_stop) / 3.0;
        let p1_stop = arm.q_left + (mid_ctrl - arm.q_left) * k_stop;
        let p2_stop = arm.q_right + (mid_ctrl - arm.q_right) * k_stop;
        let arc_stop = cadio_model::NurbsCurve::new(
            3,
            vec![arm.q_left, p1_stop, p2_stop, arm.q_right],
            vec![1.0; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to build setback end arc",
        })?;
        loop_curves.push(arc_stop);
        loop_tangents.push(arm.dir_away * -1.0);

        // Trim curve on `face_i` from `arm.q_right` to `next_arm.q_left`.
        let trim_mid = arm.q_right.midpoint(next_arm.q_left);
        let trim_line = cadio_model::NurbsCurve::new(
            1,
            vec![arm.q_right, next_arm.q_left],
            vec![1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to build setback face trim curve",
        })?;
        let f_i = find_face(body, ordered_faces[i]).ok_or(KernelError::Degenerate {
            what: "missing face_i",
        })?;
        let s_i = body.surface(f_i.surface).ok_or(KernelError::Degenerate {
            what: "missing surface_i",
        })?;
        let n_fi = s_i
            .closest_point(trim_mid, f_i.domain, tolerance.linear)
            .and_then(|pr| outward_normal_at(s_i, f_i.sense, pr.u, pr.v))
            .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        let raw_in = v_pt - trim_mid;
        let tan_in = (raw_in - n_fi * raw_in.dot(n_fi))
            .normalized()
            .unwrap_or(arm.dir_away * -1.0);
        loop_curves.push(trim_line);
        loop_tangents.push(tan_in);
    }

    let corner_patches = crate::nurbs_ops::fill_n_sided_patch(
        &loop_curves,
        &loop_tangents,
        tolerance.linear * 16.0,
    )?;
    let m_loop = loop_curves.len();
    if corner_patches.len() != m_loop {
        return Err(refuse("fill_n_sided_patch returned unexpected patch count"));
    }

    let incident_set: BTreeSet<u64> = ordered_edges.iter().map(|e| e.value()).collect();
    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        vertices: body
            .vertices
            .iter()
            .filter(|v| v.id != vertex)
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|e| !incident_set.contains(&e.id.value()))
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };

    // Create 2N boundary vertices V_j, 2N midpoint vertices M_j, and center P_c.
    let pc_pt = corner_patches[0].control[0][0];
    let pc_vid = sink.vertex_at(pc_pt);
    let mut v_ring: Vec<EntityId> = Vec::with_capacity(m_loop);
    let mut m_ring: Vec<EntityId> = Vec::with_capacity(m_loop);
    let mut e_left: Vec<EntityId> = Vec::with_capacity(m_loop);
    let mut e_right: Vec<EntityId> = Vec::with_capacity(m_loop);
    let mut e_spoke: Vec<EntityId> = Vec::with_capacity(m_loop);

    for curve in loop_curves.iter().take(m_loop) {
        let [low, _high] = curve.domain();
        let v_pt_j = curve.point_at(low);
        v_ring.push(sink.vertex_at(v_pt_j));
    }
    for j in 0..m_loop {
        let [low, high] = loop_curves[j].domain();
        let mid_u = 0.5 * (low + high);
        let (lh, rh) = crate::nurbs_ops::split_curve(&loop_curves[j], mid_u)?;
        let m_pt_j = lh.point_at(lh.domain()[1]);
        let mv = sink.vertex_at(m_pt_j);
        m_ring.push(mv);
        e_left.push(sink.push_edge(CurveDef::Nurbs(lh), [v_ring[j], mv]));
        e_right.push(sink.push_edge(CurveDef::Nurbs(rh), [mv, v_ring[(j + 1) % m_loop]]));

        let spoke_ctrl = corner_patches[j].control[0].clone();
        let spoke_curve = cadio_model::NurbsCurve::new(
            4,
            spoke_ctrl,
            vec![1.0; 5],
            vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to extract corner spoke curve",
        })?;
        e_spoke.push(sink.push_edge(CurveDef::Nurbs(spoke_curve), [pc_vid, mv]));
    }

    // Build the 2N corner patch faces.
    let n_c_approx = arms
        .iter()
        .fold(Vector3::new(0.0, 0.0, 0.0), |acc, a| {
            acc + a.dir_away * -1.0
        })
        .normalized()
        .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let mut new_faces: Vec<Face> = Vec::with_capacity(m_loop + n);
    for j in 0..m_loop {
        let prev = (j + m_loop - 1) % m_loop;
        let mut patch_nurbs = corner_patches[j].clone();
        for side in [
            crate::nurbs_ops::SurfaceSide::LowU,
            crate::nurbs_ops::SurfaceSide::HighU,
            crate::nurbs_ops::SurfaceSide::LowV,
            crate::nurbs_ops::SurfaceSide::HighV,
        ] {
            if let Ok(ext) = crate::nurbs_ops::extrapolate_surface(&patch_nurbs, side, 0.05) {
                patch_nurbs = ext;
            }
        }
        let (pdu, pdv) = patch_nurbs.domain();
        let surf_def = SurfaceDef::Nurbs(Box::new(patch_nurbs));
        let patch_normal = surf_def
            .eval(0.5 * (pdu[0] + pdu[1]), 0.5 * (pdv[0] + pdv[1]))
            .normal;
        let patch_sense = if patch_normal.dot(n_c_approx) >= 0.0 {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        let sref = sink.push_surface(surf_def);
        let coedges = vec![
            Coedge {
                edge: e_spoke[prev],
                sense: Sense::Forward,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(0.0, 0.0),
                    to: Point2::new(1.0, 0.0),
                }),
            },
            Coedge {
                edge: e_right[prev],
                sense: Sense::Forward,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(1.0, 0.0),
                    to: Point2::new(1.0, 1.0),
                }),
            },
            Coedge {
                edge: e_left[j],
                sense: Sense::Forward,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(1.0, 1.0),
                    to: Point2::new(0.0, 1.0),
                }),
            },
            Coedge {
                edge: e_spoke[j],
                sense: Sense::Reversed,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(0.0, 0.0),
                    to: Point2::new(0.0, 1.0),
                }),
            },
        ];
        new_faces.push(Face {
            id: sink.builder.id(),
            surface: sref,
            sense: patch_sense,
            loops: vec![Loop {
                coedges,
                split: None,
                internal: false,
            }],
            domain: Some(Domain::new(pdu[0], pdu[1], pdv[0], pdv[1])),
            tolerance,
        });
    }

    // Build the N ribbon faces and rail / far-arc edges.
    let mut rail_left_edges: Vec<EntityId> = Vec::with_capacity(n);
    let mut rail_right_edges: Vec<EntityId> = Vec::with_capacity(n);
    let mut arc_far_edges: Vec<EntityId> = Vec::with_capacity(n);
    let mut b_left_vids: Vec<EntityId> = Vec::with_capacity(n);
    let mut b_right_vids: Vec<EntityId> = Vec::with_capacity(n);

    for i in 0..n {
        let arm = &arms[i];
        let vl_far = sink.vertex_at(arm.b_left);
        let vr_far = sink.vertex_at(arm.b_right);
        b_left_vids.push(vl_far);
        b_right_vids.push(vr_far);
        let vl_stop = v_ring[2 * i];
        let vr_stop = v_ring[2 * i + 1];

        let e_rl = sink.push_edge(line_between(arm.b_left, arm.q_left), [vl_far, vl_stop]);
        let e_rr = sink.push_edge(line_between(arm.b_right, arm.q_right), [vr_far, vr_stop]);
        rail_left_edges.push(e_rl);
        rail_right_edges.push(e_rr);

        let d0 = (arm.q_left - arm.c_stop).normalized().unwrap_or(arm.n_left);
        let d2 = (arm.q_right - arm.c_stop)
            .normalized()
            .unwrap_or(arm.n_left);
        let bis_stop = (d0 + d2).normalized().unwrap_or(d0);
        let r_stop = arm.q_left.distance(arm.c_stop).max(tolerance.linear);
        let mid_stop = arm.c_stop + bis_stop * (r_stop / arm.w_stop);
        let k_stop = (2.0 * arm.w_stop) / 3.0;
        let p1_stop = arm.q_left + (mid_stop - arm.q_left) * k_stop;
        let p2_stop = arm.q_right + (mid_stop - arm.q_right) * k_stop;

        let mid_far = arm.mid_far;
        let k_far = (2.0 * arm.w_far) / 3.0;
        let p1_far = arm.b_left + (mid_far - arm.b_left) * k_far;
        let p2_far = arm.b_right + (mid_far - arm.b_right) * k_far;

        let arc_far_curve = CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(
                3,
                vec![arm.b_left, p1_far, p2_far, arm.b_right],
                vec![1.0; 4],
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            )
            .map_err(|_| KernelError::Degenerate {
                what: "failed to build ribbon far arc",
            })?,
        );
        let e_af = sink.push_edge(arc_far_curve, [vl_far, vr_far]);
        arc_far_edges.push(e_af);

        let mut rib_nurbs = NurbsSurface::new(
            1,
            3,
            vec![
                vec![arm.q_left, p1_stop, p2_stop, arm.q_right],
                vec![arm.b_left, p1_far, p2_far, arm.b_right],
            ],
            vec![vec![1.0; 4], vec![1.0; 4]],
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to build setback ribbon surface",
        })?;
        rib_nurbs = crate::nurbs_ops::elevate_surface_degree_u(&rib_nurbs, 2)?;
        for side in [
            crate::nurbs_ops::SurfaceSide::LowU,
            crate::nurbs_ops::SurfaceSide::HighU,
            crate::nurbs_ops::SurfaceSide::LowV,
            crate::nurbs_ops::SurfaceSide::HighV,
        ] {
            if let Ok(ext) = crate::nurbs_ops::extrapolate_surface(&rib_nurbs, side, 0.05) {
                rib_nurbs = ext;
            }
        }
        let (rdu, rdv) = rib_nurbs.domain();
        let rib_surf = SurfaceDef::Nurbs(Box::new(rib_nurbs));
        let rib_n_mid = rib_surf.eval(0.5, 0.5).normal;
        let rib_sense = if rib_n_mid.dot(arm.n_left) >= 0.0 {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        let sref = sink.push_surface(rib_surf);
        let rib_coedges = vec![
            Coedge {
                edge: e_af,
                sense: Sense::Forward,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(1.0, 0.0),
                    to: Point2::new(1.0, 1.0),
                }),
            },
            Coedge {
                edge: e_rr,
                sense: Sense::Forward,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(1.0, 1.0),
                    to: Point2::new(0.0, 1.0),
                }),
            },
            Coedge {
                edge: e_right[2 * i],
                sense: Sense::Reversed,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(0.0, 0.5),
                    to: Point2::new(0.0, 1.0),
                }),
            },
            Coedge {
                edge: e_left[2 * i],
                sense: Sense::Reversed,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(0.0, 0.0),
                    to: Point2::new(0.0, 0.5),
                }),
            },
            Coedge {
                edge: e_rl,
                sense: Sense::Reversed,
                pcurve: Some(cadio_model::PCurve::Line2 {
                    from: Point2::new(1.0, 0.0),
                    to: Point2::new(0.0, 0.0),
                }),
            },
        ];
        new_faces.push(Face {
            id: sink.builder.id(),
            surface: sref,
            sense: rib_sense,
            loops: vec![Loop {
                coedges: rib_coedges,
                split: None,
                internal: false,
            }],
            domain: Some(Domain::new(rdu[0], rdu[1], rdv[0], rdv[1])),
            tolerance,
        });
    }

    // Shorten far edges touching `arm.far_v` on each face `f_i` so they start/end at `b_right[i]` / `b_left[(i+1)%N]`.
    let mut far_edge_updates: BTreeMap<u64, (EntityId, EntityId)> = BTreeMap::new();
    for i in 0..n {
        let next = (i + 1) % n;
        let f_id = ordered_faces[i];
        let v_a = arms[i].far_v;
        let v_b = arms[next].far_v;
        let b_a = b_right_vids[i];
        let b_b = b_left_vids[next];
        if let Some(base_eid) = body
            .edges
            .iter()
            .find(|e| {
                !incident_set.contains(&e.id.value())
                    && index.faces_of_edge(e.id).contains(&f_id)
                    && ((e.vertices[0] == v_a && e.vertices[1] == v_b)
                        || (e.vertices[0] == v_b && e.vertices[1] == v_a))
            })
            .map(|e| e.id)
        {
            let e_orig = body.edge(base_eid).expect("base edge");
            let (new_v0, new_v1) = if e_orig.vertices[0] == v_a {
                (b_a, b_b)
            } else {
                (b_b, b_a)
            };
            let p0 = sink.point_of(new_v0).unwrap_or(arms[i].b_right);
            let p1 = sink.point_of(new_v1).unwrap_or(arms[next].b_left);
            if let Some(se) = sink.edges.iter_mut().find(|e| e.id == base_eid) {
                se.vertices = [new_v0, new_v1];
                let cref = CurveRef(sink.curves.len());
                sink.curves.push(line_between(p0, p1));
                se.curve = cref;
            }
            far_edge_updates.insert(base_eid.value(), (new_v0, new_v1));
        }
    }

    // Rebuild faces in the body:
    // - `ordered_faces[i]` replaces `edge_i` + `edge_{next}` with `rail_right[i]`, `e_left[2*i+1]`, `e_right[2*i+1]`, `rail_left[next]`
    // - Other faces touching `far_v` splice `arc_far[i]` between `b_left[i]` and `b_right[i]`.
    let face_to_idx: BTreeMap<u64, usize> = ordered_faces
        .iter()
        .enumerate()
        .map(|(i, fid)| (fid.value(), i))
        .collect();
    let mut occupants = Vec::with_capacity(body.shells.len());
    let mut corner_shell = 0usize;
    for (s_idx, shell) in body.shells.iter().enumerate() {
        let mut faces_out = Vec::with_capacity(shell.faces.len());
        for f in &shell.faces {
            if let Some(&i) = face_to_idx.get(&f.id.value()) {
                corner_shell = s_idx;
                let next = (i + 1) % n;
                let e_curr = ordered_edges[i];
                let e_next = ordered_edges[next];
                let mut f_new = f.clone();
                for l in &mut f_new.loops {
                    let pos_curr = l.coedges.iter().position(|c| c.edge == e_curr);
                    let pos_next = l.coedges.iter().position(|c| c.edge == e_next);
                    let curr_first = match (pos_curr, pos_next) {
                        (Some(pc), Some(pn)) => {
                            let n_c = l.coedges.len();
                            (pc + 1) % n_c == pn
                        }
                        _ => true,
                    };
                    let mut coedges = Vec::new();
                    let mut inserted = false;
                    for c in &l.coedges {
                        if c.edge == e_curr || c.edge == e_next {
                            if !inserted {
                                inserted = true;
                                if curr_first {
                                    coedges.push(Coedge {
                                        edge: rail_right_edges[i],
                                        sense: Sense::Forward,
                                        pcurve: None,
                                    });
                                    coedges.push(Coedge {
                                        edge: e_left[2 * i + 1],
                                        sense: Sense::Forward,
                                        pcurve: None,
                                    });
                                    coedges.push(Coedge {
                                        edge: e_right[2 * i + 1],
                                        sense: Sense::Forward,
                                        pcurve: None,
                                    });
                                    coedges.push(Coedge {
                                        edge: rail_left_edges[next],
                                        sense: Sense::Reversed,
                                        pcurve: None,
                                    });
                                } else {
                                    coedges.push(Coedge {
                                        edge: rail_left_edges[next],
                                        sense: Sense::Forward,
                                        pcurve: None,
                                    });
                                    coedges.push(Coedge {
                                        edge: e_right[2 * i + 1],
                                        sense: Sense::Reversed,
                                        pcurve: None,
                                    });
                                    coedges.push(Coedge {
                                        edge: e_left[2 * i + 1],
                                        sense: Sense::Reversed,
                                        pcurve: None,
                                    });
                                    coedges.push(Coedge {
                                        edge: rail_right_edges[i],
                                        sense: Sense::Reversed,
                                        pcurve: None,
                                    });
                                }
                            }
                        } else {
                            let mut cc = c.clone();
                            cc.pcurve = None;
                            coedges.push(cc);
                        }
                    }
                    l.coedges = coedges;
                }
                ensure_face_pcurves(&sink, &mut f_new, tolerance);
                faces_out.push(f_new);
            } else {
                let mut f_new = f.clone();
                for l in &mut f_new.loops {
                    let m = l.coedges.len();
                    let mut patched = Vec::with_capacity(m + n);
                    for ci in 0..m {
                        let c = &l.coedges[ci];
                        let mut cc = c.clone();
                        cc.pcurve = None;
                        patched.push(cc);
                        let next_c = &l.coedges[(ci + 1) % m];
                        let c_end = sink.edges.iter().find(|e| e.id == c.edge).map(|e| {
                            if c.sense == Sense::Forward {
                                e.vertices[1]
                            } else {
                                e.vertices[0]
                            }
                        });
                        let ns = sink.edges.iter().find(|e| e.id == next_c.edge).map(|e| {
                            if next_c.sense == Sense::Forward {
                                e.vertices[0]
                            } else {
                                e.vertices[1]
                            }
                        });
                        if let (Some(ce), Some(ns)) = (c_end, ns)
                            && ce != ns
                        {
                            for i in 0..n {
                                if ce == b_left_vids[i] && ns == b_right_vids[i] {
                                    patched.push(Coedge {
                                        edge: arc_far_edges[i],
                                        sense: Sense::Forward,
                                        pcurve: None,
                                    });
                                    break;
                                } else if ce == b_right_vids[i] && ns == b_left_vids[i] {
                                    patched.push(Coedge {
                                        edge: arc_far_edges[i],
                                        sense: Sense::Reversed,
                                        pcurve: None,
                                    });
                                    break;
                                }
                            }
                        }
                    }
                    l.coedges = patched;
                }
                ensure_face_pcurves(&sink, &mut f_new, tolerance);
                faces_out.push(f_new);
            }
        }
        occupants.push(faces_out);
    }
    if let Some(shell) = occupants.get_mut(corner_shell) {
        shell.extend(new_faces);
    }

    finalize_blend_body(sink, occupants, &ordered_edges, tolerance)
}
