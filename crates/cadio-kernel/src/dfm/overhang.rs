//! Deterministic 3D-printing overhang evaluation on B-Rep solids.
//!
//! Overhang angle is measured from vertical (the build axis):
//! - A vertical wall (`n ⟂ build_dir`) has `0°` overhang.
//! - A `45°` downward-facing chamfer has `45°` overhang.
//! - A horizontal downward-facing ceiling (`n = -build_dir`) has `90°` overhang.
//! - Upward-facing surfaces (`dot(n, build_dir) >= 0`) have `0°` overhang.
//!
//! Build-plate contact faces lying at the body's minimum projection along `build_dir` whose
//! outward normal aligns with `-build_dir` are excluded.

use std::collections::BTreeSet;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use cadio_model::{Body, CurveDef, EntityId, Face, Sense, SurfaceDef, Tolerance, Vector3};

use crate::classify::PreparedFaceTrim;
use crate::dfm::{normalize_axis, outward_normal_uv, validate_tolerance};
use crate::error::KernelError;
use crate::surface_eval::SurfaceEval;
use crate::wall::{parameter_box, rim_points};

/// Deterministic grid resolution per parameter axis for non-analytic / trimmed surfaces.
const GRID_STEPS: usize = 16;

/// Result of deterministic overhang evaluation on a solid body.
#[derive(Clone, Debug, PartialEq)]
pub struct OverhangReport {
    /// Maximum overhang angle from vertical across all non-build-plate faces, in degrees.
    pub worst_overhang_deg: f64,
    /// Persistent face ids whose overhang exceeds `limit_deg`, in ascending id order.
    pub offending_faces: Vec<EntityId>,
    /// Normalized build direction used for evaluation.
    pub build_dir: Vector3,
    /// Allowed overhang angle limit from vertical, in degrees.
    pub limit_deg: f64,
}

/// Evaluate 3D-printing overhang angles of `body` relative to `build_dir` against `limit_deg`.
///
/// Uses closed-form extrema on analytic surfaces (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`)
/// clamped to each face's trimmed `(u, v)` domain, plus deterministic grid sampling for freeform
/// (`Nurbs`, `Offset`, `Revolution`, `Extrusion`) and trimmed boundaries. Build-plate contact
/// faces lying on the body's minimum projection along `build_dir` with outward normal aligned with
/// `-build_dir` are excluded.
pub fn evaluate_overhang(
    body: &Body,
    build_dir: Vector3,
    limit_deg: f64,
    tolerance: Tolerance,
) -> Result<OverhangReport, KernelError> {
    validate_tolerance(tolerance)?;
    let build_dir = normalize_axis(build_dir, "build_dir must be a non-zero finite vector")?;
    if !(limit_deg.is_finite() && (0.0..=90.0).contains(&limit_deg)) {
        return Err(KernelError::Degenerate {
            what: "overhang limit_deg must be finite and within 0..=90 degrees",
        });
    }

    let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    if faces.is_empty() {
        return Err(KernelError::Degenerate {
            what: "body has no faces to evaluate for overhang",
        });
    }

    let linear_tol = tolerance.linear() * body.extent().max(1.0);
    let ang_tol_rad = tolerance.angular().max(1e-4);
    let ang_tol_deg = ang_tol_rad.to_degrees().max(1e-3);
    let down = build_dir * -1.0;

    // Pass 1: compute exact minimum projection of the body along `build_dir`.
    let mut min_proj = f64::INFINITY;
    let mut face_ranges = Vec::with_capacity(faces.len());
    let mut face_trims = Vec::with_capacity(faces.len());

    for face in &faces {
        let Some(surface) = body.surface(face.surface) else {
            face_ranges.push(((0.0, 0.0), (0.0, 0.0)));
            face_trims.push(None);
            continue;
        };
        let range = parameter_box(body, face, surface, tolerance);
        let trim = PreparedFaceTrim::new(body, face, tolerance);

        // Rim / vertex points.
        for pt in rim_points(body, face, 8) {
            let proj = Vector3::from(pt).dot(build_dir);
            if proj.is_finite() && proj < min_proj {
                min_proj = proj;
            }
        }
        // Closed-form and grid surface samples for curved bodies whose extrema lie off vertices.
        for (u, v) in candidate_uvs(surface, face, range, down, true) {
            if trim.as_ref().is_none_or(|t| t.contains_uv((u, v))) {
                let pt = surface.eval(u, v).point;
                let proj = Vector3::from(pt).dot(build_dir);
                if proj.is_finite() && proj < min_proj {
                    min_proj = proj;
                }
            }
        }
        face_ranges.push(range);
        face_trims.push(trim);
    }

    if !min_proj.is_finite() {
        return Err(KernelError::Degenerate {
            what: "body has no finite geometry to evaluate for overhang",
        });
    }

    // Pass 2: evaluate maximum overhang angle per non-build-plate face.
    let mut worst_overhang_deg = 0.0_f64;
    let mut offending: BTreeSet<EntityId> = BTreeSet::new();

    for (idx, face) in faces.iter().enumerate() {
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        let range = face_ranges[idx];
        let trim = face_trims[idx].as_ref();

        if is_build_plate_face(
            body,
            face,
            surface,
            build_dir,
            min_proj,
            linear_tol,
            ang_tol_rad,
        ) {
            continue;
        }

        let face_worst = face_max_overhang_deg(body, face, surface, range, trim, down, tolerance);
        if face_worst > worst_overhang_deg {
            worst_overhang_deg = face_worst;
        }
        if face_worst > limit_deg + ang_tol_deg {
            offending.insert(face.id);
        }
    }

    Ok(OverhangReport {
        worst_overhang_deg,
        offending_faces: offending.into_iter().collect(),
        build_dir,
        limit_deg,
    })
}

/// Whether `face` is a build-plate contact face: planar, outward normal aligned with `-build_dir`,
/// and lying at `min_proj` within `linear_tol`.
#[allow(clippy::too_many_arguments)]
fn is_build_plate_face(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    build_dir: Vector3,
    min_proj: f64,
    linear_tol: f64,
    ang_tol_rad: f64,
) -> bool {
    let SurfaceDef::Plane { origin, normal } = surface else {
        return false;
    };
    let Some(unit_n) = normal.normalized() else {
        return false;
    };
    let outward = match face.sense {
        Sense::Forward => unit_n,
        Sense::Reversed => unit_n * -1.0,
    };
    let down = build_dir * -1.0;
    if outward.dot(down) < ang_tol_rad.cos() {
        return false;
    }
    // Verify plane projection equals min_proj.
    let plane_proj = Vector3::from(*origin).dot(build_dir);
    if (plane_proj - min_proj).abs() <= linear_tol * 4.0 {
        return true;
    }
    // Also check rim points in case origin is far from the face trim.
    let pts = rim_points(body, face, 8);
    !pts.is_empty()
        && pts
            .iter()
            .all(|p| (Vector3::from(*p).dot(build_dir) - min_proj).abs() <= linear_tol * 4.0)
}

/// Maximum overhang angle (degrees from vertical) on a single face.
fn face_max_overhang_deg(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    range: ((f64, f64), (f64, f64)),
    trim: Option<&PreparedFaceTrim<'_>>,
    down: Vector3,
    tolerance: Tolerance,
) -> f64 {
    // Fast exact closed form for planar faces.
    if let SurfaceDef::Plane { normal, .. } = surface {
        let Some(unit_n) = normal.normalized() else {
            return 0.0;
        };
        let outward = match face.sense {
            Sense::Forward => unit_n,
            Sense::Reversed => unit_n * -1.0,
        };
        return normal_overhang_deg(outward, down);
    }

    let mut max_dot = 0.0_f64;

    // 1. Closed-form analytic extrema + deterministic grid samples inside the trimmed domain.
    for (u, v) in candidate_uvs(surface, face, range, down, false) {
        if trim.is_some_and(|t| !t.contains_uv((u, v))) {
            continue;
        }
        if let Some(n) = outward_normal_uv(surface, face, u, v) {
            let d = n.dot(down);
            if d > max_dot {
                max_dot = d;
            }
        }
    }

    // 2. Boundary rim points (catches extrema clipped onto trim edges).
    let linear_tol = tolerance.linear() * body.extent().max(1.0);
    for pt in rim_points(body, face, 8) {
        if let Some(proj) = surface.closest_point(pt, None, linear_tol)
            && let Some(n) = outward_normal_uv(surface, face, proj.u, proj.v)
        {
            let d = n.dot(down);
            if d > max_dot {
                max_dot = d;
            }
        }
    }

    dot_to_overhang_deg(max_dot)
}

/// Overhang angle in degrees from vertical given outward unit normal `n` and `down = -build_dir`.
fn normal_overhang_deg(n: Vector3, down: Vector3) -> f64 {
    dot_to_overhang_deg(n.dot(down))
}

fn dot_to_overhang_deg(dot_down: f64) -> f64 {
    if dot_down <= 0.0 {
        0.0
    } else {
        dot_down.clamp(0.0, 1.0).asin().to_degrees()
    }
}

/// Generate closed-form analytic extremum candidates + deterministic grid `(u, v)` samples.
fn candidate_uvs(
    surface: &SurfaceDef,
    face: &Face,
    range: ((f64, f64), (f64, f64)),
    down: Vector3,
    for_min_proj: bool,
) -> Vec<(f64, f64)> {
    let ((u0, u1), (v0, v1)) = range;
    let sign = match face.sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    let mut uvs = Vec::new();

    match surface {
        SurfaceDef::Plane { .. } => {
            uvs.push(((u0 + u1) * 0.5, (v0 + v1) * 0.5));
        }
        SurfaceDef::Cylinder { axis, .. } => {
            if let Some(axis) = axis.normalized() {
                let (right, up) = CurveDef::basis(axis);
                let a = right.dot(down);
                let b = up.dot(down);
                let u_star = b.atan2(a);
                let v_mid = (v0 + v1) * 0.5;
                let v_samples = [v0, v_mid, v1];
                for &u_base in &[u_star, u_star + PI] {
                    for u_w in wrap_periodic(u_base, u0, u1, TAU) {
                        for &v in &v_samples {
                            uvs.push((u_w, v));
                        }
                    }
                }
            }
            push_grid(&mut uvs, range, if for_min_proj { 8 } else { GRID_STEPS });
        }
        SurfaceDef::Cone { axis, .. } => {
            if let Some(axis) = axis.normalized() {
                let (right, up) = CurveDef::basis(axis);
                let a = right.dot(down);
                let b = up.dot(down);
                let u_star = b.atan2(a);
                let v_mid = (v0 + v1) * 0.5;
                let v_samples = [v0, v_mid, v1];
                for &u_base in &[u_star, u_star + PI] {
                    for u_w in wrap_periodic(u_base, u0, u1, TAU) {
                        for &v in &v_samples {
                            uvs.push((u_w, v));
                        }
                    }
                }
            }
            push_grid(&mut uvs, range, if for_min_proj { 8 } else { GRID_STEPS });
        }
        SurfaceDef::Sphere { .. } => {
            let target = down * sign;
            for &dir in &[target, target * -1.0] {
                let u_star = dir.y.atan2(dir.x);
                let v_star = dir.z.clamp(-1.0, 1.0).asin();
                for u_w in wrap_periodic(u_star, u0, u1, TAU) {
                    let v_clamped = v_star.clamp(v0.min(v1), v0.max(v1));
                    uvs.push((u_w, v_clamped));
                }
            }
            // Poles if within range.
            for &v_pole in &[-FRAC_PI_2, FRAC_PI_2] {
                if v_pole >= v0.min(v1) && v_pole <= v0.max(v1) {
                    uvs.push(((u0 + u1) * 0.5, v_pole));
                }
            }
            push_grid(&mut uvs, range, if for_min_proj { 8 } else { GRID_STEPS });
        }
        SurfaceDef::Torus { axis, .. } => {
            if let Some(axis) = axis.normalized() {
                let (right, up) = CurveDef::basis(axis);
                let a = right.dot(down);
                let b = up.dot(down);
                let c = axis.dot(down);
                let r_ab = (a * a + b * b).sqrt();
                let u_star = b.atan2(a);
                for &(u_base, radial_proj) in &[(u_star, r_ab), (u_star + PI, -r_ab)] {
                    let v_star = (sign * c).atan2(sign * radial_proj);
                    for u_w in wrap_periodic(u_base, u0, u1, TAU) {
                        for &v_base in &[v_star, v_star + PI] {
                            for v_w in wrap_periodic(v_base, v0, v1, TAU) {
                                uvs.push((u_w, v_w));
                            }
                        }
                    }
                }
            }
            push_grid(&mut uvs, range, if for_min_proj { 8 } else { GRID_STEPS });
        }
        SurfaceDef::Nurbs(_)
        | SurfaceDef::Offset { .. }
        | SurfaceDef::Revolution { .. }
        | SurfaceDef::Extrusion { .. } => {
            push_grid(&mut uvs, range, GRID_STEPS);
        }
    }

    uvs
}

/// Wrap `angle` by multiples of `period` into `[lo, hi]`, returning all matches (plus clamped).
fn wrap_periodic(angle: f64, a: f64, b: f64, period: f64) -> Vec<f64> {
    let lo = a.min(b);
    let hi = a.max(b);
    if !angle.is_finite() || !lo.is_finite() || !hi.is_finite() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let k_start = ((lo - angle) / period).floor() as i64 - 1;
    let k_end = ((hi - angle) / period).ceil() as i64 + 1;
    for k in k_start..=k_end {
        let candidate = angle + (k as f64) * period;
        if candidate >= lo - 1e-9 && candidate <= hi + 1e-9 {
            out.push(candidate.clamp(lo, hi));
        }
    }
    out
}

/// Push a deterministic `(steps + 1) x (steps + 1)` grid over `range`.
fn push_grid(uvs: &mut Vec<(f64, f64)>, range: ((f64, f64), (f64, f64)), steps: usize) {
    let ((u0, u1), (v0, v1)) = range;
    if !(u0.is_finite() && u1.is_finite() && v0.is_finite() && v1.is_finite()) {
        return;
    }
    let denom = steps.max(1) as f64;
    for i in 0..=steps {
        let u = u0 + (u1 - u0) * (i as f64) / denom;
        for j in 0..=steps {
            let v = v0 + (v1 - v0) * (j as f64) / denom;
            uvs.push((u, v));
        }
    }
}

/// Compute the body's minimum projection along a unit axis (shared with CNC datum detection).
pub(crate) fn body_min_projection(
    body: &Body,
    faces: &[&Face],
    axis: Vector3,
    tolerance: Tolerance,
) -> Option<f64> {
    let mut min_proj = f64::INFINITY;
    let down = axis * -1.0;
    for face in faces {
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        for pt in rim_points(body, face, 8) {
            let proj = Vector3::from(pt).dot(axis);
            if proj.is_finite() && proj < min_proj {
                min_proj = proj;
            }
        }
        let range = parameter_box(body, face, surface, tolerance);
        let trim = PreparedFaceTrim::new(body, face, tolerance);
        for (u, v) in candidate_uvs(surface, face, range, down, true) {
            if trim.as_ref().is_none_or(|t| t.contains_uv((u, v))) {
                let pt = surface.eval(u, v).point;
                let proj = Vector3::from(pt).dot(axis);
                if proj.is_finite() && proj < min_proj {
                    min_proj = proj;
                }
            }
        }
    }
    min_proj.is_finite().then_some(min_proj)
}

/// Expose `is_build_plate_face` for CNC single-setup bottom-datum exclusion.
#[allow(clippy::too_many_arguments)]
pub(crate) fn is_datum_plane_face(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    axis: Vector3,
    min_proj: f64,
    linear_tol: f64,
    ang_tol_rad: f64,
) -> bool {
    is_build_plate_face(body, face, surface, axis, min_proj, linear_tol, ang_tol_rad)
}
