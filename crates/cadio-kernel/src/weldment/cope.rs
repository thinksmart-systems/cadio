//! Exact B-Rep saddle coping of a secondary structural member against a curved primary member.

use cadio_model::{Body, BodyKind, Plane, Point3, Profile, SurfaceDef, Tolerance, Vector3};

use crate::capability::{BooleanOperation, Limit};
use crate::classify::{PointLocation, classify_point};
use crate::error::KernelError;
use crate::extrude::extrude_on;
use crate::fuse::{FuseOptions, general_fuse_with_options};

use super::shell_utils::{extract_outer_solid_envelope, keep_shell_containing_anchor};

/// Cope (saddle-trim) `member` against `primary` (cylinder, swept pipe, hollow tube, or torus),
/// retaining only the single closed manifold shell containing `keep_anchor`.
///
/// Handles:
/// - Hollow primary tubes (extracting/capping the outer solid envelope before subtraction AND
///   filtering connected shells so zero floating islands remain inside the primary's bore).
/// - Both `OD_secondary < OD_primary` and equal-OD (`OD_secondary == OD_primary`) saddle tangency.
/// - Tube-to-torus and tube-to-swept-pipe saddle coping.
pub fn cope_member_to_body(
    member: &Body,
    primary: &Body,
    keep_anchor: Point3,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if member.kind != BodyKind::Solid || member.shells.iter().all(|s| s.faces.is_empty()) {
        return Err(KernelError::Degenerate {
            what: "secondary member to cope must be a non-empty solid body",
        });
    }
    if primary.kind != BodyKind::Solid || primary.shells.iter().all(|s| s.faces.is_empty()) {
        return Err(KernelError::Degenerate {
            what: "primary body for coping must be a non-empty solid body",
        });
    }
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
    {
        return Err(KernelError::Degenerate {
            what: "tolerance must be finite and positive",
        });
    }

    // Extract solid outer envelope when `primary` is hollow so the secondary member is cut cleanly
    // at the primary's outer surface without leaving a detached tip inside the primary's bore.
    let envelope = extract_outer_solid_envelope(primary, tolerance);
    let tool = envelope.as_ref().unwrap_or(primary);

    if matches!(
        classify_point(tool, keep_anchor, tolerance),
        Ok(PointLocation::Inside)
    ) {
        return Err(KernelError::Degenerate {
            what: "keep_anchor lies inside the primary body",
        });
    }

    let mut last_err = match try_cope_subtraction(member, tool, keep_anchor, tolerance) {
        Ok(kept) => return Ok(kept),
        Err(err) => err,
    };

    // Equal-OD cylinder-cylinder saddle intersections are codimension-1 singularities (two crossed
    // ellipses tangent at the saddle crowns where `n_a × n_b = 0`). When exact cellular imprinting
    // refuses that singular equal-radius intersection, an infinitesimal radial relief
    // (`50·tol`..`150·tol`, i.e. `5e-6`..`1.5e-5` mm at default tolerance, strictly below
    // `contact_tol = 1e-3` mm) unfolds the singularity into a clean transverse saddle while
    // guaranteeing zero interference and full-perimeter contact with `primary`.
    if has_equal_od_cylindrical_saddle(member, tool, tolerance) {
        let lin = tolerance.linear();
        for eps in [lin * 50.0, lin * 150.0] {
            let Some(relieved_tool) = inflate_cylindrical_envelope(tool, eps, tolerance) else {
                break;
            };
            match try_cope_subtraction(member, &relieved_tool, keep_anchor, tolerance) {
                Ok(kept) => return Ok(kept),
                Err(err) => last_err = err,
            }
        }
    }

    // If an outer envelope was synthesized and subtracting it failed, fall back once to
    // subtracting `primary` directly and discarding any bore island via connected-shell filtering.
    if envelope.is_some() {
        match try_cope_subtraction(member, primary, keep_anchor, tolerance) {
            Ok(kept) => return Ok(kept),
            Err(err) => last_err = err,
        }
    }

    Err(last_err)
}

fn try_cope_subtraction(
    member: &Body,
    tool: &Body,
    keep_anchor: Point3,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let fuse_res = general_fuse_with_options(
        member,
        tool,
        BooleanOperation::Removal,
        FuseOptions::default(),
        tolerance,
    )?;
    keep_shell_containing_anchor(&fuse_res.body, keep_anchor, tolerance)
}

/// Extract `(origin, unit_axis, radius)` if `tool` is a solid cylindrical envelope (all non-planar
/// faces share one cylinder axis and outer radius).
fn single_cylindrical_envelope_surface(
    tool: &Body,
    tolerance: Tolerance,
) -> Option<(Point3, Vector3, f64)> {
    let mut cyl: Option<(Point3, Vector3, f64)> = None;
    for surface in &tool.surfaces {
        match surface {
            SurfaceDef::Plane { .. } => {}
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            } => {
                let unit_axis = axis.normalized()?;
                match cyl {
                    None => cyl = Some((*origin, unit_axis, *radius)),
                    Some((o0, a0, r0)) => {
                        if a0.dot(unit_axis).abs() < 1.0 - 1e-6
                            || (r0 - *radius).abs() > tolerance.linear() * 10.0
                        {
                            return None;
                        }
                        // Verify coaxiality: offset from o0 to origin is parallel to a0.
                        let d = Vector3::from(*origin) - Vector3::from(o0);
                        let perp = d - a0 * d.dot(a0);
                        if perp.length() > tolerance.linear() * 10.0 {
                            return None;
                        }
                    }
                }
            }
            _ => return None,
        }
    }
    cyl
}

/// Returns `true` when `tool` is a single cylindrical envelope of radius `R` and `member` carries
/// a non-parallel cylindrical wall with the same outer radius (within tolerance), which forms a
/// codimension-1 saddle tangency at the saddle crowns.
pub(crate) fn has_equal_od_cylindrical_saddle(
    member: &Body,
    tool: &Body,
    tolerance: Tolerance,
) -> bool {
    let Some((_, tool_axis, tool_radius)) = single_cylindrical_envelope_surface(tool, tolerance)
    else {
        return false;
    };
    let radius_tol = (tolerance.linear() * 100.0).max(tool_radius * 1e-6);
    member.surfaces.iter().any(|surface| {
        let SurfaceDef::Cylinder { axis, radius, .. } = surface else {
            return false;
        };
        let Some(member_axis) = axis.normalized() else {
            return false;
        };
        tool_axis.cross(member_axis).length() > tolerance.angular()
            && (*radius - tool_radius).abs() <= radius_tol
    })
}

/// If `tool` is a solid cylindrical envelope (all non-planar faces share one cylinder axis and
/// outer radius), rebuild a solid cylinder with `radius + eps` covering the exact same axial span.
fn inflate_cylindrical_envelope(tool: &Body, eps: f64, tolerance: Tolerance) -> Option<Body> {
    let (origin, axis, radius) = single_cylindrical_envelope_surface(tool, tolerance)?;
    let mut min_s = f64::INFINITY;
    let mut max_s = f64::NEG_INFINITY;
    let o_vec = Vector3::from(origin);
    for v in &tool.vertices {
        let s = (Vector3::from(v.point) - o_vec).dot(axis);
        min_s = min_s.min(s);
        max_s = max_s.max(s);
    }
    if !min_s.is_finite() || !max_s.is_finite() || max_s - min_s <= tolerance.linear() {
        return None;
    }

    let mid_s = 0.5 * (min_s + max_s);
    let half_len = 0.5 * (max_s - min_s);
    let mid_v = o_vec + axis * mid_s;
    let mid_pt = Point3::new(mid_v.x, mid_v.y, mid_v.z);
    let (u_axis, _) = cadio_model::CurveDef::basis(axis);
    let plane = Plane::new(mid_pt, axis, u_axis);

    extrude_on(
        &Profile::circle(radius + eps),
        plane,
        Limit::offset(half_len),
        Limit::offset(half_len),
        tolerance,
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadio_model::{Point2, Segment, Turn};

    fn hollow_tube(od: f64, wall: f64, plane: Plane, tol: Tolerance) -> Body {
        let r_out = od * 0.5;
        let r_in = r_out - wall;
        let outer = vec![Segment::Arc {
            centre: Point2::new(0.0, 0.0),
            radius: r_out,
            from: Point2::new(r_out, 0.0),
            to: Point2::new(r_out, 0.0),
            turn: Turn::Ccw,
        }];
        let inner = vec![Segment::Arc {
            centre: Point2::new(0.0, 0.0),
            radius: r_in,
            from: Point2::new(r_in, 0.0),
            to: Point2::new(r_in, 0.0),
            turn: Turn::Cw,
        }];
        let profile = Profile::from_segments(outer).with_holes(vec![inner]);
        extrude_on(
            &profile,
            plane,
            Limit::offset(0.01),
            Limit::offset(80.0),
            tol,
        )
        .unwrap_or_else(|e| panic!("hollow tube: {e}"))
    }

    #[test]
    fn equal_od_saddle_predicate_distinguishes_singular_and_transverse_pairs() {
        let tol = Tolerance::default();
        let primary_env = extrude_on(
            &Profile::circle(15.0),
            Plane::xy(),
            Limit::offset(60.0),
            Limit::offset(60.0),
            tol,
        )
        .unwrap_or_else(|e| panic!("primary env: {e}"));
        let plane_x = Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
            Vector3::new(0.0, 1.0, 0.0),
        );
        let equal_branch = hollow_tube(30.0, 2.5, plane_x, tol);
        let smaller_branch = hollow_tube(24.0, 2.0, plane_x, tol);
        let coaxial_branch = hollow_tube(30.0, 2.5, Plane::xy(), tol);

        assert!(has_equal_od_cylindrical_saddle(
            &equal_branch,
            &primary_env,
            tol
        ));
        assert!(!has_equal_od_cylindrical_saddle(
            &smaller_branch,
            &primary_env,
            tol
        ));
        assert!(!has_equal_od_cylindrical_saddle(
            &coaxial_branch,
            &primary_env,
            tol
        ));
    }
}
