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

    let lin = tolerance.linear();
    let option_ladder = [
        FuseOptions::default(),
        FuseOptions {
            fuzzy_tolerance: Some(lin * 10.0),
            ..Default::default()
        },
        FuseOptions {
            simplify_faces: false,
            simplify_merged_curves: false,
            fuzzy_tolerance: Some(lin * 10.0),
            ..Default::default()
        },
    ];

    let mut last_err: Option<KernelError> = None;
    for options in option_ladder {
        match general_fuse_with_options(member, tool, BooleanOperation::Removal, options, tolerance)
        {
            Ok(fuse_res) => {
                if let Ok(kept) =
                    keep_shell_containing_anchor(&fuse_res.body, keep_anchor, tolerance)
                {
                    return Ok(kept);
                }
            }
            Err(err) => {
                last_err = Some(err);
            }
        }
    }

    // Equal-OD cylinder-cylinder saddle intersections are codimension-1 singularities (two crossed
    // ellipses tangent at the saddle crowns). When exact SSI refuses due to tangency, an
    // infinitesimal radial relief (`1e-4`..`5e-4` mm, strictly below default `contact_tol = 1e-3`)
    // unfolds the singularity into a clean transverse saddle while guaranteeing zero interference
    // and full-perimeter contact with `primary`.
    for eps in [lin * 10.0, lin * 50.0] {
        let Some(relieved_tool) = inflate_cylindrical_envelope(tool, eps, tolerance) else {
            break;
        };
        for options in [
            FuseOptions::default(),
            FuseOptions {
                simplify_faces: false,
                simplify_merged_curves: false,
                ..Default::default()
            },
        ] {
            match general_fuse_with_options(
                member,
                &relieved_tool,
                BooleanOperation::Removal,
                options,
                tolerance,
            ) {
                Ok(fuse_res) => {
                    if let Ok(kept) =
                        keep_shell_containing_anchor(&fuse_res.body, keep_anchor, tolerance)
                    {
                        return Ok(kept);
                    }
                }
                Err(err) => {
                    last_err = Some(err);
                }
            }
        }
    }

    // If an outer envelope was synthesized and all attempts failed, try subtracting `primary`
    // directly and relying on connected-shell filtering to discard any bore island.
    if envelope.is_some() {
        for options in option_ladder {
            match general_fuse_with_options(
                member,
                primary,
                BooleanOperation::Removal,
                options,
                tolerance,
            ) {
                Ok(fuse_res) => {
                    if let Ok(kept) =
                        keep_shell_containing_anchor(&fuse_res.body, keep_anchor, tolerance)
                    {
                        return Ok(kept);
                    }
                }
                Err(err) => {
                    last_err = Some(err);
                }
            }
        }
    }

    Err(last_err.unwrap_or(KernelError::Degenerate {
        what: "cope_member_to_body failed to produce a valid closed shell containing keep_anchor",
    }))
}

/// If `tool` is a solid cylindrical envelope (all non-planar faces share one cylinder axis and
/// outer radius), rebuild a solid cylinder with `radius + eps` covering the exact same axial span.
fn inflate_cylindrical_envelope(tool: &Body, eps: f64, tolerance: Tolerance) -> Option<Body> {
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

    let (origin, axis, radius) = cyl?;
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
