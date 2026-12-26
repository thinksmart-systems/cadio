//! 3-axis exact B-Rep ball-end surface finishing with closed-form curvature-compensated scallop bounds.
//!
//! Uses exact [`SurfaceEval::eval`] and [`SurfaceEval::curvature`] over analytic and NURBS faces:
//! $$s = 2\sqrt{2 R_{\text{eff}} h_{\text{target}} - h_{\text{target}}^2}, \quad
//!   R_{\text{eff}} = \frac{R}{1 + \kappa_{\text{convex}} R}$$
//! and verifies `max_measured_scallop_mm <= target_scallop_mm` directly from exact sphere-to-surface
//! ray cusp geometry between adjacent passes.

use cadio_model::{
    Body, Face, FaceId, Point2, Point3, Sense, SurfaceDef, ToolSpec, ToolpathMove, Vector3,
};

use crate::classify::PreparedFaceTrim;
use crate::surface_eval::SurfaceEval;

use super::{CamError, body_aabb, face_surface, find_face, sample_loop_3d};

/// Maximum permitted cross-feed passes per face in `generate_ball_end_3axis` before refusing.
pub const MAX_BALL_END_PASSES: usize = 4_096;

/// Maximum permitted along-pass stations per pass in `generate_ball_end_3axis` before refusing.
pub const MAX_BALL_END_ALONG: usize = 2_048;

/// Analytical and directly measured scallop telemetry from `generate_ball_end_3axis`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BallEndScallopMetrics {
    pub target_scallop_mm: f64,
    pub computed_stepover_mm: f64,
    pub max_measured_scallop_mm: f64,
}

/// Closed-form stepover `s` for a ball-end cutter of radius `ball_radius_mm`, target scallop
/// `target_scallop_mm`, and signed cross-feed surface curvature `signed_convex_curvature`:
/// - `> 0`: convex surface curving away from cutter (`R_eff = R / (1 + k * R) < R`)
/// - `= 0`: flat surface (`R_eff = R`)
/// - `< 0`: concave surface curving toward cutter (`R_eff = R / (1 + k * R) > R`, provided `1 + k * R > 0`)
pub fn analytical_stepover_mm(
    ball_radius_mm: f64,
    target_scallop_mm: f64,
    signed_convex_curvature: f64,
) -> Result<f64, CamError> {
    if !ball_radius_mm.is_finite() || ball_radius_mm <= 0.0 {
        return Err(CamError::InvalidParameters {
            reason: "ball_radius_mm must be finite and > 0".to_owned(),
        });
    }
    if !target_scallop_mm.is_finite() || target_scallop_mm <= 0.0 {
        return Err(CamError::InvalidParameters {
            reason: "target_scallop_mm must be finite and > 0".to_owned(),
        });
    }

    let denom = 1.0 + signed_convex_curvature * ball_radius_mm;
    if denom <= 1e-6 {
        return Err(CamError::InaccessibleFeature {
            operation: "ball_end_3axis".to_owned(),
            face_id: None,
            reason: format!(
                "concave surface curvature ({signed_convex_curvature:.5} 1/mm) is tighter than ball radius ({ball_radius_mm:.3} mm)"
            ),
        });
    }
    // Clamp effective radius safely for near-conformal concave curvature so stepover never exceeds 1.8 * R.
    let r_eff = (ball_radius_mm / denom).min(ball_radius_mm * 4.0);
    if target_scallop_mm >= r_eff {
        return Err(CamError::InvalidParameters {
            reason: format!(
                "target_scallop_mm ({target_scallop_mm}) >= effective radius ({r_eff:.4})"
            ),
        });
    }
    let radicand =
        (2.0 * r_eff * target_scallop_mm - target_scallop_mm * target_scallop_mm).max(0.0);
    let stepover = 2.0 * radicand.sqrt();
    Ok(stepover.min(ball_radius_mm * 1.8))
}

/// Exact geometric cusp height measured along unit outward surface normal `mid_normal` at B-Rep
/// surface midpoint `mid_point` between two adjacent ball-end passes with sphere centers `c_a`, `c_b`.
pub fn measure_scallop_height_mm(
    mid_point: Point3,
    mid_normal: Vector3,
    c_a: Point3,
    c_b: Point3,
    ball_radius_mm: f64,
) -> f64 {
    let t_a = ray_sphere_entry(mid_point, mid_normal, c_a, ball_radius_mm);
    let t_b = ray_sphere_entry(mid_point, mid_normal, c_b, ball_radius_mm);
    match (t_a, t_b) {
        (Some(a), Some(b)) => a.min(b).max(0.0),
        (Some(a), None) => a.max(0.0),
        (None, Some(b)) => b.max(0.0),
        // Neither ball sphere covers the midpoint ray -> uncut ridge between passes!
        (None, None) => ball_radius_mm,
    }
}

fn ray_sphere_entry(origin: Point3, dir: Vector3, center: Point3, radius: f64) -> Option<f64> {
    let v = origin - center;
    let b = v.dot(dir);
    let c = v.dot(v) - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let root = -b - disc.sqrt();
    Some(root)
}

/// Generate exact B-Rep 3-axis ball-end finishing toolpaths across `target_face_ids`.
pub(crate) fn generate_ball_end_3axis(
    body: &Body,
    tool: &ToolSpec,
    target_face_ids: &[u64],
    target_scallop_mm: f64,
    step_along_mm: f64,
    safe_z_mm: f64,
    gouge_tol: f64,
) -> Result<(Vec<ToolpathMove>, BallEndScallopMetrics), CamError> {
    let bounds = body_aabb(body)?;
    let clear_z = bounds.max.z + safe_z_mm;
    let r = tool.radius_mm();

    let mut moves = Vec::new();
    let mut min_stepover = f64::INFINITY;
    let mut max_measured_scallop = 0.0_f64;

    for &raw_id in target_face_ids {
        let fid = FaceId::new(raw_id);
        let face = find_face(body, fid)?;
        let surface = face_surface(body, face)?;
        let (face_moves, stepover, measured) = finish_single_face(
            body,
            face,
            surface,
            tool,
            r,
            target_scallop_mm,
            step_along_mm,
            clear_z,
            gouge_tol,
        )?;
        min_stepover = min_stepover.min(stepover);
        max_measured_scallop = max_measured_scallop.max(measured);
        moves.extend(face_moves);
    }

    if moves.is_empty() {
        return Err(CamError::InaccessibleFeature {
            operation: "ball_end_3axis".to_owned(),
            face_id: target_face_ids.first().copied().map(FaceId::new),
            reason: "no accessible upward-facing B-Rep surface region found for 3-axis finishing"
                .to_owned(),
        });
    }

    Ok((
        moves,
        BallEndScallopMetrics {
            target_scallop_mm,
            computed_stepover_mm: if min_stepover.is_finite() {
                min_stepover
            } else {
                analytical_stepover_mm(r, target_scallop_mm, 0.0)?
            },
            max_measured_scallop_mm: max_measured_scallop,
        },
    ))
}

#[allow(clippy::too_many_arguments)]
fn finish_single_face(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    tool: &ToolSpec,
    r: f64,
    target_scallop_mm: f64,
    step_along_mm: f64,
    clear_z: f64,
    gouge_tol: f64,
) -> Result<(Vec<ToolpathMove>, f64, f64), CamError> {
    let sense_sign = match face.sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };

    // Determine exact trimmed parameter bounds `(u_min..u_max, v_min..v_max)` and outer + internal
    // hole inclusion predicate from the face's actual trim loops (including trimmed/holed NURBS).
    let trim = resolve_face_trim(body, face, surface)?;
    let (u_min, u_max, v_min, v_max) = (trim.u_min, trim.u_max, trim.v_min, trim.v_max);

    // Sample surface grid to measure physical arc lengths along u/v and peak convex curvature
    // strictly inside the trimmed face (ignoring discarded carrier regions and internal holes).
    let probe_n = 9usize;
    let mut max_convex_k = 0.0_f64;
    let mut min_concave_k = 0.0_f64;
    let mut u_len_max = 0.0_f64;
    let mut v_len_max = 0.0_f64;
    let mut accessible_samples = 0usize;

    for iv in 0..=probe_n {
        let v = v_min + (v_max - v_min) * (iv as f64 / probe_n as f64);
        let mut row_len = 0.0;
        let mut prev_p: Option<Point3> = None;
        for iu in 0..=probe_n {
            let u = u_min + (u_max - u_min) * (iu as f64 / probe_n as f64);
            let s = surface.eval(u, v);
            if let Some(pp) = prev_p {
                row_len += pp.distance(s.point);
            }
            prev_p = Some(s.point);

            if !trim.contains(u, v) {
                continue;
            }
            let n = s.normal * sense_sign;
            if n.z > 0.05 {
                accessible_samples += 1;
            }

            let curv = surface.curvature(u, v);
            for k_raw in curv.principal {
                if !k_raw.is_finite() {
                    continue;
                }
                // `SurfaceEval` reports `-1/R` for outward convex cylinders/spheres (when `sense == Forward`).
                // Flipping sign with `-sense_sign` yields `+1/R` for convex and `-1/R` for concave!
                let k_convex = -sense_sign * k_raw;
                if k_convex > max_convex_k {
                    max_convex_k = k_convex;
                }
                if k_convex < min_concave_k {
                    min_concave_k = k_convex;
                }
            }
        }
        u_len_max = u_len_max.max(row_len);
    }

    for iu in 0..=probe_n {
        let u = u_min + (u_max - u_min) * (iu as f64 / probe_n as f64);
        let mut col_len = 0.0;
        let mut prev_p: Option<Point3> = None;
        for iv in 0..=probe_n {
            let v = v_min + (v_max - v_min) * (iv as f64 / probe_n as f64);
            let s = surface.eval(u, v);
            if let Some(pp) = prev_p {
                col_len += pp.distance(s.point);
            }
            prev_p = Some(s.point);
        }
        v_len_max = v_len_max.max(col_len);
    }

    if accessible_samples == 0 {
        return Err(CamError::InaccessibleFeature {
            operation: "ball_end_3axis".to_owned(),
            face_id: Some(face.face_id()),
            reason: "target face normal does not face upward (+Z) for 3-axis ball-end milling"
                .to_owned(),
        });
    }

    // Refuse upfront if concave curvature radius is tighter than the ball cutter radius!
    if min_concave_k < -1e-9 && (1.0 + min_concave_k * r) < -gouge_tol / r.max(1e-6) {
        return Err(CamError::GougeDetected {
            operation: "ball_end_3axis".to_owned(),
            move_index: 0,
            face_id: face.face_id(),
            penetration_mm: (r - 1.0 / (-min_concave_k)).max(gouge_tol * 2.0),
        });
    }

    // Compute conservative analytical stepover using peak convex curvature across the face
    // (0.96 safety factor ensures discrete chordal passes stay strictly <= target_scallop_mm).
    let raw_stepover = analytical_stepover_mm(r, target_scallop_mm, max_convex_k)?;
    let stepover = (raw_stepover * 0.96).max(1e-4);

    // On cylinders and cones `u` is the curved circumferential direction and `v` is the straight
    // ruling; stepping across `u` and cutting along `v` aligns passes with the ruling and puts
    // curvature-compensated stepover directly across the curved profile!
    let step_across_u = matches!(
        surface,
        SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. }
    );
    let (step_len, along_len) = if step_across_u {
        (u_len_max, v_len_max)
    } else {
        (v_len_max, u_len_max)
    };
    let effective_along = if !step_across_u && max_convex_k > 1e-6 {
        let r_surf = 1.0 / max_convex_k;
        let max_chord = 2.0 * (2.0 * (r_surf + r) * (gouge_tol * 0.4)).sqrt();
        step_along_mm.min(max_chord.max(0.25))
    } else {
        step_along_mm
    };

    let required_passes = (step_len / stepover).ceil() as usize;
    if required_passes > MAX_BALL_END_PASSES {
        return Err(CamError::InvalidParameters {
            reason: format!(
                "ball_end_3axis requires {required_passes} passes (exceeds safety cap {MAX_BALL_END_PASSES}) \
                 for stepover {stepover:.4} mm over {step_len:.2} mm span; subdivide the face or relax target_scallop_mm"
            ),
        });
    }
    let required_along = (along_len / effective_along).ceil() as usize;
    if required_along > MAX_BALL_END_ALONG {
        return Err(CamError::InvalidParameters {
            reason: format!(
                "ball_end_3axis requires {required_along} along-pass stations (exceeds safety cap {MAX_BALL_END_ALONG}) \
                 for step {effective_along:.4} mm over {along_len:.2} mm span; subdivide the face or increase step_along_mm"
            ),
        });
    }
    let n_passes = required_passes.max(2);
    let n_along = required_along.max(4);

    // Sample CL passes and ball centers along exact B-Rep surface; split on inaccessible gaps.
    // On curved surfaces require `n.z > 0.2` so vertical walls are not grazed by the shank.
    let min_nz = if matches!(surface, SurfaceDef::Plane { .. }) {
        0.05
    } else {
        0.2
    };

    type PassSample = (Option<usize>, f64, f64, Point3, Point3);
    let max_chord_err = (gouge_tol * 0.25).max(1e-5);
    let eval_valid_uv = |u: f64, v: f64| -> Option<(Point3, Point3)> {
        let s = surface.eval(u, v);
        let n = (s.normal * sense_sign)
            .normalized()
            .filter(|n| n.z > min_nz)?;
        let ball_center = s.point + n * r;
        let cl = Point3::new(ball_center.x, ball_center.y, ball_center.z - r);
        Some((ball_center, cl))
    };
    let mut pass_segments: Vec<(usize, Vec<PassSample>)> = Vec::with_capacity(n_passes + 1);
    for ip in 0..=n_passes {
        let tp = ip as f64 / n_passes as f64;
        let station_uv = |ia: usize| -> (f64, f64) {
            let ta = ia as f64 / n_along as f64;
            if step_across_u {
                (u_min + (u_max - u_min) * tp, v_min + (v_max - v_min) * ta)
            } else {
                (u_min + (u_max - u_min) * ta, v_min + (v_max - v_min) * tp)
            }
        };

        let mut current_seg: Vec<PassSample> = Vec::with_capacity(n_along + 1);
        let mut prev_uv = station_uv(0);
        if trim.contains(prev_uv.0, prev_uv.1)
            && let Some((c0, cl0)) = eval_valid_uv(prev_uv.0, prev_uv.1)
        {
            current_seg.push((Some(0), prev_uv.0, prev_uv.1, c0, cl0));
        }

        for ia in 1..=n_along {
            let curr_uv = station_uv(ia);
            // Clip each station-to-station segment against every trim rim so passes finish right
            // up to hole/outer boundaries on BOTH sides before retracting safely over gaps.
            let spans = trim.clip_segment_uv(prev_uv, curr_uv);
            if spans.is_empty() {
                if !current_seg.is_empty() {
                    pass_segments.push((ip, std::mem::take(&mut current_seg)));
                }
                prev_uv = curr_uv;
                continue;
            }

            let lerp_uv = |t: f64| -> (f64, f64) {
                (
                    prev_uv.0 + (curr_uv.0 - prev_uv.0) * t,
                    prev_uv.1 + (curr_uv.1 - prev_uv.1) * t,
                )
            };

            for (t0, t1) in spans {
                let starts_at_prev = t0 <= 1e-6;
                let ends_at_curr = t1 >= 1.0 - 1e-6;
                let inset = ((t1 - t0) * 1e-4).min(1e-5);
                let t0_eval = if starts_at_prev {
                    0.0
                } else {
                    (t0 + inset).min(0.5 * (t0 + t1))
                };
                let t1_eval = if ends_at_curr {
                    1.0
                } else {
                    (t1 - inset).max(0.5 * (t0 + t1))
                };

                if !starts_at_prev || current_seg.is_empty() {
                    if !current_seg.is_empty() {
                        pass_segments.push((ip, std::mem::take(&mut current_seg)));
                    }
                    let uv0 = lerp_uv(t0_eval);
                    if let Some((c0, cl0)) = eval_valid_uv(uv0.0, uv0.1) {
                        let tag0 = starts_at_prev.then_some(ia - 1);
                        current_seg.push((tag0, uv0.0, uv0.1, c0, cl0));
                    }
                }

                let uv1 = lerp_uv(t1_eval);
                if let Some((c1, cl1)) = eval_valid_uv(uv1.0, uv1.1) {
                    if let Some(&(_, pu, pv, p_center, _)) = current_seg.last() {
                        let mut sub_pts = Vec::new();
                        let continuous = refine_ball_chord(
                            surface,
                            &trim,
                            sense_sign,
                            min_nz,
                            r,
                            max_chord_err,
                            (pu, pv, p_center),
                            (uv1.0, uv1.1, c1),
                            0,
                            &mut sub_pts,
                        );
                        if continuous {
                            current_seg.extend(sub_pts);
                        } else {
                            pass_segments.push((ip, std::mem::take(&mut current_seg)));
                        }
                    }
                    let tag1 = ends_at_curr.then_some(ia);
                    current_seg.push((tag1, uv1.0, uv1.1, c1, cl1));
                } else if !current_seg.is_empty() {
                    pass_segments.push((ip, std::mem::take(&mut current_seg)));
                }

                if !ends_at_curr && !current_seg.is_empty() {
                    pass_segments.push((ip, std::mem::take(&mut current_seg)));
                }
            }

            prev_uv = curr_uv;
        }
        if !current_seg.is_empty() {
            pass_segments.push((ip, current_seg));
        }
    }

    if pass_segments.is_empty() {
        return Err(CamError::InaccessibleFeature {
            operation: "ball_end_3axis".to_owned(),
            face_id: Some(face.face_id()),
            reason: "no accessible trimmed UV samples on target face".to_owned(),
        });
    }

    // Directly measure exact scallop height between every pair of consecutive passes (`ip` & `ip + 1`)
    // on the B-Rep surface without silently skipping wide pass gaps!
    let mut max_measured = 0.0_f64;
    for idx in 0..pass_segments.len() {
        let (ip_a, row_a) = &pass_segments[idx];
        for (ip_b, row_b) in &pass_segments[idx + 1..] {
            if *ip_b > ip_a + 1 {
                break;
            }
            if *ip_b != ip_a + 1 {
                continue;
            }
            let mut ia_pos = 0usize;
            let mut ib_pos = 0usize;
            while ia_pos < row_a.len() && ib_pos < row_b.len() {
                let (ka_opt, ua, va, ca, _) = row_a[ia_pos];
                let Some(ka) = ka_opt else {
                    ia_pos += 1;
                    continue;
                };
                let (kb_opt, ub, vb, cb, _) = row_b[ib_pos];
                let Some(kb) = kb_opt else {
                    ib_pos += 1;
                    continue;
                };
                if ka == kb {
                    let u_mid = 0.5 * (ua + ub);
                    let v_mid = 0.5 * (va + vb);
                    if trim.contains(u_mid, v_mid) {
                        let mid_s = surface.eval(u_mid, v_mid);
                        if let Some(mid_n) = (mid_s.normal * sense_sign).normalized() {
                            let h = measure_scallop_height_mm(mid_s.point, mid_n, ca, cb, r);
                            if h > max_measured {
                                max_measured = h;
                            }
                        }
                    }
                    ia_pos += 1;
                    ib_pos += 1;
                } else if ka < kb {
                    ia_pos += 1;
                } else {
                    ib_pos += 1;
                }
            }
        }
    }

    if max_measured > target_scallop_mm + 1e-6 {
        return Err(CamError::InvalidParameters {
            reason: format!(
                "measured scallop height ({max_measured:.6} mm) exceeded target_scallop_mm ({target_scallop_mm:.6} mm)"
            ),
        });
    }

    // Emit zig-zag CL moves with safe retract when jumping across holes/trim gaps or distant rows.
    let mut moves = Vec::new();
    let mut forward = true;
    let mut prev_end: Option<(f64, f64, Point3)> = None;
    let mut prev_ip: Option<usize> = None;
    for &(ip, ref row) in &pass_segments {
        if prev_ip.is_some_and(|p| p != ip) {
            forward = !forward;
        }
        let ordered: Vec<(f64, f64, Point3)> = if forward {
            row.iter().map(|&(_, u, v, _, cl)| (u, v, cl)).collect()
        } else {
            row.iter()
                .rev()
                .map(|&(_, u, v, _, cl)| (u, v, cl))
                .collect()
        };
        let (first_u, first_v, first) = ordered[0];
        let split_across_gap = prev_ip == Some(ip);
        let needs_retract = match prev_end {
            None => true,
            Some((pu, pv, pe)) => {
                split_across_gap
                    || pe.distance(first) > stepover * 2.5
                    || trim.segment_crosses_gap((pu, pv), (first_u, first_v))
            }
        };
        if needs_retract {
            if let Some((_, _, pe)) = prev_end {
                moves.push(ToolpathMove::Rapid {
                    to: [pe.x, pe.y, clear_z],
                });
            }
            moves.push(ToolpathMove::Rapid {
                to: [first.x, first.y, clear_z],
            });
            moves.push(ToolpathMove::Linear {
                to: [first.x, first.y, first.z],
                feed_mm_min: tool.plunge_mm_min,
            });
        } else {
            moves.push(ToolpathMove::Linear {
                to: [first.x, first.y, first.z],
                feed_mm_min: tool.feed_mm_min,
            });
        }
        for &(_, _, cl) in &ordered[1..] {
            moves.push(ToolpathMove::Linear {
                to: [cl.x, cl.y, cl.z],
                feed_mm_min: tool.feed_mm_min,
            });
        }
        prev_end = ordered.last().copied();
        prev_ip = Some(ip);
    }
    if let Some((_, _, pe)) = prev_end {
        moves.push(ToolpathMove::Rapid {
            to: [pe.x, pe.y, clear_z],
        });
    }

    Ok((moves, stepover, max_measured))
}

/// Adaptively bisect a ball-end CL chord in UV whenever surface curvature or boundary normal twist
/// causes the linear ball-center chord to deviate from the exact offset surface beyond `max_err`.
///
/// Returns `false` if any interior midpoint exits the face trim or becomes too steep (`n.z <= min_nz`),
/// signaling the caller to split the pass and retract safely across the gap.
#[allow(clippy::too_many_arguments)]
fn refine_ball_chord(
    surface: &SurfaceDef,
    trim: &FaceUvTrim<'_>,
    sense_sign: f64,
    min_nz: f64,
    r: f64,
    max_err: f64,
    start: (f64, f64, Point3),
    end: (f64, f64, Point3),
    depth: usize,
    out: &mut Vec<(Option<usize>, f64, f64, Point3, Point3)>,
) -> bool {
    if depth >= 6 {
        return true;
    }
    let um = 0.5 * (start.0 + end.0);
    let vm = 0.5 * (start.1 + end.1);
    if !trim.contains(um, vm) {
        return false;
    }
    let sm = surface.eval(um, vm);
    let Some(nm) = (sm.normal * sense_sign)
        .normalized()
        .filter(|n| n.z > min_nz)
    else {
        return false;
    };
    let cm = sm.point + nm * r;
    let chord_mid = Point3::new(
        0.5 * (start.2.x + end.2.x),
        0.5 * (start.2.y + end.2.y),
        0.5 * (start.2.z + end.2.z),
    );
    if chord_mid.distance(cm) <= max_err {
        return true;
    }
    let mid = (um, vm, cm);
    if !refine_ball_chord(
        surface,
        trim,
        sense_sign,
        min_nz,
        r,
        max_err,
        start,
        mid,
        depth + 1,
        out,
    ) {
        return false;
    }
    let cl_m = Point3::new(cm.x, cm.y, cm.z - r);
    out.push((None, um, vm, cm, cl_m));
    refine_ball_chord(
        surface,
        trim,
        sense_sign,
        min_nz,
        r,
        max_err,
        mid,
        end,
        depth + 1,
        out,
    )
}

struct FaceUvTrim<'a> {
    u_min: f64,
    u_max: f64,
    v_min: f64,
    v_max: f64,
    prepared: Option<PreparedFaceTrim<'a>>,
    fallback_outer: Option<Vec<Point2>>,
}

impl FaceUvTrim<'_> {
    fn contains(&self, u: f64, v: f64) -> bool {
        if let Some(prepared) = &self.prepared {
            return prepared.contains_uv((u, v));
        }
        self.fallback_outer
            .as_ref()
            .is_none_or(|poly| point_in_or_on_uv_poly(Point2::new(u, v), poly))
    }

    fn clip_segment_uv(&self, a: (f64, f64), b: (f64, f64)) -> Vec<(f64, f64)> {
        if let Some(prepared) = &self.prepared {
            return prepared.clip_segment_uv(a, b);
        }
        let Some(poly) = &self.fallback_outer else {
            return vec![(0.0, 1.0)];
        };
        let mut ts = vec![0.0_f64, 1.0_f64];
        let n = poly.len();
        for i in 0..n {
            let c = poly[i];
            let d = poly[(i + 1) % n];
            let rx = b.0 - a.0;
            let ry = b.1 - a.1;
            let sx = d.x - c.x;
            let sy = d.y - c.y;
            let denom = rx * sy - ry * sx;
            if denom.abs() <= 1e-14 {
                continue;
            }
            let qpx = c.x - a.0;
            let qpy = c.y - a.1;
            let t = (qpx * sy - qpy * sx) / denom;
            let u = (qpx * ry - qpy * rx) / denom;
            if t > 1e-6 && t < 1.0 - 1e-6 && (-1e-7..=1.0 + 1e-7).contains(&u) {
                ts.push(t);
            }
        }
        ts.sort_by(f64::total_cmp);
        let mut valid: Vec<(f64, f64)> = Vec::new();
        for pair in ts.windows(2) {
            if pair[1] - pair[0] <= 1e-6 {
                continue;
            }
            let tm = 0.5 * (pair[0] + pair[1]);
            let p = Point2::new(a.0 + (b.0 - a.0) * tm, a.1 + (b.1 - a.1) * tm);
            if point_in_or_on_uv_poly(p, poly) {
                if let Some(last) = valid.last_mut()
                    && (pair[0] - last.1).abs() <= 1e-6
                {
                    last.1 = pair[1];
                } else {
                    valid.push((pair[0], pair[1]));
                }
            }
        }
        valid
    }

    fn segment_crosses_gap(&self, a: (f64, f64), b: (f64, f64)) -> bool {
        if let Some(prepared) = &self.prepared {
            return prepared.segment_crosses_gap_uv(a, b);
        }
        let spans = self.clip_segment_uv(a, b);
        !(spans.len() == 1 && spans[0].0 <= 1e-6 && spans[0].1 >= 1.0 - 1e-6)
    }
}

fn resolve_face_trim<'a>(
    body: &'a Body,
    face: &Face,
    surface: &SurfaceDef,
) -> Result<FaceUvTrim<'a>, CamError> {
    // Primary exact path: kernel `PreparedFaceTrim` handles outer loops, internal hole loops,
    // `PCurve`s, 3D inversion fallback, periodic bands, and trimmed NURBS patches uniformly.
    if let Some(prepared) = PreparedFaceTrim::new(body, face, body.tolerance) {
        let ((mut u_min, mut u_max), (mut v_min, mut v_max)) = prepared.range();
        if let SurfaceDef::Nurbs(nurbs) = surface {
            let ([nu0, nu1], [nv0, nv1]) = nurbs.domain();
            u_min = u_min.max(nu0);
            u_max = u_max.min(nu1);
            v_min = v_min.max(nv0);
            v_max = v_max.min(nv1);
        }
        if matches!(surface, SurfaceDef::Cylinder { .. }) && (u_max - u_min) < std::f64::consts::PI
        {
            u_min = 0.0;
            u_max = std::f64::consts::TAU;
        }
        if u_min.is_finite()
            && u_max.is_finite()
            && v_min.is_finite()
            && v_max.is_finite()
            && (u_max - u_min) > 1e-9
            && (v_max - v_min) > 1e-9
        {
            return Ok(FaceUvTrim {
                u_min,
                u_max,
                v_min,
                v_max,
                prepared: Some(prepared),
                fallback_outer: None,
            });
        }
    }

    // Fallback when a face lacks a buildable trim chart (e.g., synthetic untrimmed test face).
    if let SurfaceDef::Nurbs(nurbs) = surface {
        let ([u0, u1], [v0, v1]) = nurbs.domain();
        return Ok(FaceUvTrim {
            u_min: u0,
            u_max: u1,
            v_min: v0,
            v_max: v1,
            prepared: None,
            fallback_outer: None,
        });
    }
    let outer = face
        .outer_loop()
        .ok_or_else(|| CamError::UnsupportedGeometry {
            reason: format!("face `{}` has no outer loop", face.face_id()),
        })?;
    let pts3 = sample_loop_3d(body, outer)?;
    let mut uv_pts = Vec::with_capacity(pts3.len());
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    for p in pts3 {
        if let Some(proj) = surface.closest_point(p, None, 1e-6) {
            u_min = u_min.min(proj.u);
            u_max = u_max.max(proj.u);
            v_min = v_min.min(proj.v);
            v_max = v_max.max(proj.v);
            uv_pts.push(Point2::new(proj.u, proj.v));
        }
    }
    if matches!(surface, SurfaceDef::Cylinder { .. }) && (u_max - u_min) < std::f64::consts::PI {
        u_min = 0.0;
        u_max = std::f64::consts::TAU;
    }
    if !u_min.is_finite()
        || !v_min.is_finite()
        || (u_max - u_min) <= 1e-9
        || (v_max - v_min) <= 1e-9
    {
        return Err(CamError::UnsupportedGeometry {
            reason: format!(
                "could not resolve non-degenerate UV domain on face `{}`",
                face.face_id()
            ),
        });
    }
    let use_poly = matches!(surface, SurfaceDef::Plane { .. }) && uv_pts.len() >= 3;
    Ok(FaceUvTrim {
        u_min,
        u_max,
        v_min,
        v_max,
        prepared: None,
        fallback_outer: use_poly.then_some(uv_pts),
    })
}

fn point_in_or_on_uv_poly(p: Point2, poly: &[Point2]) -> bool {
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let abx = b.x - a.x;
        let aby = b.y - a.y;
        let len_sq = abx * abx + aby * aby;
        let t = if len_sq <= 1e-18 {
            0.0
        } else {
            (((p.x - a.x) * abx + (p.y - a.y) * aby) / len_sq).clamp(0.0, 1.0)
        };
        let dx = p.x - (a.x + t * abx);
        let dy = p.y - (a.y + t * aby);
        if dx.hypot(dy) <= 1e-5 {
            return true;
        }
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let pi = poly[i];
        let pj = poly[j];
        if (pi.y > p.y) != (pj.y > p.y) {
            let x_int = pj.x + (p.y - pj.y) * (pi.x - pj.x) / (pi.y - pj.y);
            if p.x < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}
