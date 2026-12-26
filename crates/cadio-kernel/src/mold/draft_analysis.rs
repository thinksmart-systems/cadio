//! Exact `SurfaceEval` pull-direction draft-angle and geometric ray-undercut analysis.

use std::collections::BTreeMap;

use cadio_model::{
    Body, BodyKind, DraftAnalysisReport, DraftClassification, EntityId, Face, FaceDraftEntry,
    MoldSide, Point3, Sense, Tolerance, Vector3, validate_min_draft_angle,
};

use crate::capability::{BooleanOperation, Capability};
use crate::classify::{PointLocation, PreparedRayFace, classify_point, sample_interior_point};
use crate::error::KernelError;
use crate::surface_eval::SurfaceEval;

/// Number of interior grid samples per parametric direction on each face.
const GRID_STEPS: usize = 7;

/// Outward normal sign for a face sense.
#[inline]
pub(crate) fn sense_sign(sense: Sense) -> f64 {
    match sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    }
}

/// Analyze draft angles and geometric straight-pull undercuts on every face of a closed solid `Body`.
///
/// For each face, evaluates exact outward unit normals `n(u, v)` via [`SurfaceEval`] across a
/// deterministic trimmed `(u, v)` lattice and boundary edge samples:
/// - Draft angle: `alpha = asin(clamp(n . pull, -1, 1))` in degrees (`+90` top, `0` vertical, `-90` bottom).
/// - Geometric ray-undercut: shoots exact trimmed-B-Rep rays along `+pull` (for cavity-facing samples)
///   and `-pull` (for core-facing samples) using [`PreparedRayFace`] to detect overhanging lips,
///   recessed side pockets, and reverse-trapped faces.
///
/// Refuses non-solid/empty bodies, zero/non-finite pull directions, and out-of-range
/// `min_draft_angle_deg` upfront with a typed [`KernelError`].
pub fn analyze_draft_undercuts(
    body: &Body,
    pull_direction: Vector3,
    min_draft_angle_deg: f64,
    tolerance: Tolerance,
) -> Result<DraftAnalysisReport, KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            "draft analysis requires a closed solid body",
        ));
    }
    if body.shells.is_empty() || body.face_count() == 0 {
        return Err(KernelError::Degenerate {
            what: "solid body has no faces for draft analysis",
        });
    }
    let pull = pull_direction.normalized().ok_or(KernelError::Degenerate {
        what: "pull direction must be finite and non-zero",
    })?;
    if validate_min_draft_angle(min_draft_angle_deg).is_err() {
        return Err(KernelError::Degenerate {
            what: "min_draft_angle_deg must be finite and strictly in (0, 89)",
        });
    }
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(KernelError::Degenerate {
            what: "draft analysis tolerance must be positive and finite",
        });
    }

    // Collect faces in deterministic ascending EntityId order.
    let mut ordered_faces: Vec<&Face> = body.shells.iter().flat_map(|s| s.faces.iter()).collect();
    ordered_faces.sort_by_key(|f| f.id.value());

    // Precompute PreparedRayFace and sense sign for exact trimmed ray intersection queries.
    let mut ray_faces: Vec<(EntityId, f64, &cadio_model::SurfaceDef, PreparedRayFace<'_>)> =
        Vec::with_capacity(ordered_faces.len());
    for &face in &ordered_faces {
        if let Some(surface) = body.surface(face.surface)
            && let Some(prepared) = PreparedRayFace::new(body, face, tolerance)
        {
            ray_faces.push((face.id, sense_sign(face.sense), surface, prepared));
        }
    }

    let lin_tol = tolerance.linear().max(1e-7);
    let ray_offset = (lin_tol * 25.0).max(1e-4);
    let rim_margin = (lin_tol * 40.0).max(1e-3);
    let zero_deg_eps = 1e-3;
    let draft_tol_deg = 1e-4;

    let mut faces_map: BTreeMap<u64, FaceDraftEntry> = BTreeMap::new();
    let mut undercut_face_ids: Vec<u64> = Vec::new();
    let mut positive_draft_count = 0usize;
    let mut insufficient_draft_count = 0usize;
    let mut zero_draft_count = 0usize;
    let mut undercut_count = 0usize;

    for &face in &ordered_faces {
        let surface = body
            .surface(face.surface)
            .ok_or(KernelError::InvalidTopology {
                check: "face references missing surface",
            })?;
        let s_sign = sense_sign(face.sense);
        let prepared = ray_faces
            .iter()
            .find(|(fid, _, _, _)| *fid == face.id)
            .map(|(_, _, _, p)| p);

        // Gather interior and boundary samples deterministically.
        let (interior_samples, all_samples) = collect_face_samples(
            body, face, surface, s_sign, prepared, lin_tol, rim_margin, tolerance,
        );

        let mut min_draft = f64::INFINITY;
        let mut max_draft = f64::NEG_INFINITY;
        let mut min_abs_draft = f64::INFINITY;

        for (_, n_out) in &all_samples {
            let alpha = n_out.dot(pull).clamp(-1.0, 1.0).asin().to_degrees();
            min_draft = min_draft.min(alpha);
            max_draft = max_draft.max(alpha);
            min_abs_draft = min_abs_draft.min(alpha.abs());
        }

        if !min_draft.is_finite() || !max_draft.is_finite() {
            min_draft = 0.0;
            max_draft = 0.0;
            min_abs_draft = 0.0;
        }

        let side = if min_draft > zero_deg_eps {
            MoldSide::Cavity
        } else if max_draft < -zero_deg_eps {
            MoldSide::Core
        } else {
            MoldSide::Straddling
        };

        // Geometric ray-undercut check across strictly interior face samples.
        let mut ray_undercut = false;
        for &(pt, n_out) in &interior_samples {
            let alpha = n_out.dot(pull).clamp(-1.0, 1.0).asin().to_degrees();
            let start = pt + n_out * ray_offset;
            // Skip if offset point landed inside the solid (thin-feature micro-gap).
            if matches!(
                classify_point(body, start, tolerance),
                Ok(PointLocation::Inside)
            ) {
                continue;
            }
            if alpha > zero_deg_eps {
                if ray_reenters_solid(
                    body, start, pull, face.id, ray_offset, &ray_faces, tolerance,
                ) {
                    ray_undercut = true;
                    break;
                }
            } else if alpha < -zero_deg_eps {
                if ray_reenters_solid(
                    body,
                    start,
                    pull * -1.0,
                    face.id,
                    ray_offset,
                    &ray_faces,
                    tolerance,
                ) {
                    ray_undercut = true;
                    break;
                }
            } else {
                // Vertical wall sample: undercut only if BOTH +pull and -pull are blocked.
                let blocked_plus = ray_reenters_solid(
                    body, start, pull, face.id, ray_offset, &ray_faces, tolerance,
                );
                if blocked_plus
                    && ray_reenters_solid(
                        body,
                        start,
                        pull * -1.0,
                        face.id,
                        ray_offset,
                        &ray_faces,
                        tolerance,
                    )
                {
                    ray_undercut = true;
                    break;
                }
            }
        }

        let classification = if ray_undercut {
            undercut_count += 1;
            undercut_face_ids.push(face.id.value());
            DraftClassification::Undercut
        } else if max_draft.abs().max(min_draft.abs()) <= zero_deg_eps {
            zero_draft_count += 1;
            DraftClassification::ZeroDraft
        } else if min_abs_draft + draft_tol_deg < min_draft_angle_deg {
            insufficient_draft_count += 1;
            DraftClassification::InsufficientDraft
        } else {
            positive_draft_count += 1;
            DraftClassification::PositiveDraft
        };

        faces_map.insert(
            face.id.value(),
            FaceDraftEntry {
                face_id: face.id.value(),
                min_draft_deg: clean_zero(min_draft),
                max_draft_deg: clean_zero(max_draft),
                side,
                classification,
                ray_undercut,
            },
        );
    }

    Ok(DraftAnalysisReport {
        pull_direction: [clean_zero(pull.x), clean_zero(pull.y), clean_zero(pull.z)],
        min_draft_angle_deg,
        faces: faces_map,
        undercut_face_ids,
        positive_draft_count,
        insufficient_draft_count,
        zero_draft_count,
        undercut_count,
    })
}

fn clean_zero(v: f64) -> f64 {
    if v.abs() <= 1e-12 { 0.0 } else { v }
}

type OrientedSample = (Point3, Vector3);

/// Collect `(interior_samples, all_samples)` of `(point, outward_unit_normal)` on `face`.
#[allow(clippy::too_many_arguments)]
fn collect_face_samples(
    body: &Body,
    face: &Face,
    surface: &cadio_model::SurfaceDef,
    s_sign: f64,
    prepared: Option<&PreparedRayFace<'_>>,
    lin_tol: f64,
    rim_margin: f64,
    tolerance: Tolerance,
) -> (Vec<OrientedSample>, Vec<OrientedSample>) {
    let mut interior = Vec::new();
    let mut all = Vec::new();

    // 1. Collect boundary points for rim-distance filtering and UV range estimation.
    let mut rim_pts = Vec::new();
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    let mut push_uv_bound = |u: f64, v: f64| {
        if u.is_finite() && v.is_finite() {
            u_min = u_min.min(u);
            u_max = u_max.max(u);
            v_min = v_min.min(v);
            v_max = v_max.max(v);
        }
    };

    if let Some(dom) = face.domain {
        push_uv_bound(dom.u0, dom.v0);
        push_uv_bound(dom.u1, dom.v1);
    }

    for lp in &face.loops {
        for ce in &lp.coedges {
            let Some(edge) = body.edge(ce.edge) else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            for step in 0..=8 {
                let t = step as f64 / 8.0;
                let pt = curve.point_at(t);
                rim_pts.push(pt);
                if let Some(proj) = surface.closest_point(pt, face.domain, lin_tol) {
                    push_uv_bound(proj.u, proj.v);
                    if step == 2 || step == 4 || step == 6 {
                        let s = surface.eval(proj.u, proj.v);
                        if let Some(n) = (s.normal * s_sign).normalized() {
                            all.push((s.point, n));
                        }
                    }
                }
            }
        }
    }

    // 2. Guaranteed strictly interior sample furthest from every rim.
    if let Some((pt, (u, v))) = sample_interior_point(body, face, tolerance) {
        push_uv_bound(u, v);
        let s = surface.eval(u, v);
        if let Some(n) = (s.normal * s_sign).normalized() {
            interior.push((pt, n));
            all.push((pt, n));
        }
    }

    // 3. Deterministic interior lattice over the trimmed (u, v) box.
    if u_min.is_finite() && u_max > u_min && v_min.is_finite() && v_max > v_min {
        for i in 0..GRID_STEPS {
            let u = u_min + (u_max - u_min) * (i as f64 + 0.5) / GRID_STEPS as f64;
            for j in 0..GRID_STEPS {
                let v = v_min + (v_max - v_min) * (j as f64 + 0.5) / GRID_STEPS as f64;
                if let Some(prep) = prepared
                    && !prep.contains_uv((u, v))
                {
                    continue;
                }
                let s = surface.eval(u, v);
                let Some(n) = (s.normal * s_sign).normalized() else {
                    continue;
                };
                all.push((s.point, n));
                let near_rim = rim_pts.iter().any(|rp| rp.distance(s.point) < rim_margin);
                if !near_rim {
                    interior.push((s.point, n));
                }
            }
        }
    }

    (interior, all)
}

/// Returns `true` when a ray starting at `origin` (just outside the solid) along unit `direction`
/// genuinely enters the solid body at `t > min_t`.
fn ray_reenters_solid(
    body: &Body,
    origin: Point3,
    direction: Vector3,
    self_face_id: EntityId,
    min_t: f64,
    ray_faces: &[(EntityId, f64, &cadio_model::SurfaceDef, PreparedRayFace<'_>)],
    tolerance: Tolerance,
) -> bool {
    let mut closest_entering: Option<(f64, Point3)> = None;
    for (fid, s_sign, surface, prep) in ray_faces {
        let hits = prep.hits(origin, direction);
        for hit in hits {
            if hit.t <= min_t * 2.0 {
                continue;
            }
            if *fid == self_face_id && hit.t <= min_t * 4.0 {
                continue;
            }
            if hit.grazing {
                continue;
            }
            let sample = surface.eval(hit.uv.0, hit.uv.1);
            let Some(n_out) = (sample.normal * *s_sign).normalized() else {
                continue;
            };
            // Entering a closed solid from outside means outward normal opposes the ray direction.
            if direction.dot(n_out) < -1e-3
                && closest_entering.is_none_or(|(best_t, _)| hit.t < best_t)
            {
                closest_entering = Some((hit.t, hit.point));
            }
        }
    }
    if let Some((_, hit_pt)) = closest_entering {
        // Confirm point slightly past entry lies inside the solid (guards against tangent sliver).
        let probe = hit_pt + direction * min_t;
        if matches!(
            classify_point(body, probe, tolerance),
            Ok(PointLocation::Inside)
        ) {
            return true;
        }
        // Also try smaller step for thin walls (< 2 * min_t).
        let fine_probe = hit_pt + direction * (min_t * 0.1);
        return matches!(
            classify_point(body, fine_probe, tolerance),
            Ok(PointLocation::Inside)
        );
    }
    false
}
