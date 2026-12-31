//! Local self-intersection recovery and offset trimming for 2D prism profiles and 3D solids.
//!
//! When a solid with thin steps, narrow ribs, shallow ledges, or concave corners is shelled or
//! offset, adjacent offset faces can intersect locally before the solid collapses globally. This
//! module provides exact local trimming in two layers:
//!
//! 1. [`erode_profile_trimmed`]: exact 2D offset arrangement for concave prism profiles, computing
//!    the boundary of `{ q in P : dist(q, dP) >= wall }` from shifted edges and reflex corner arcs.
//! 2. [`shell_with_local_trimming`] and [`outward_offset_with_local_trimming`]: exact 3D wall-slab
//!    boolean trimming for planar and planar-cylindrical stepped/ribbed solids while continuing to
//!    refuse curvature collapse and macroscopic wall-through-wall collapse honestly.

use std::collections::BTreeSet;

use cadio_model::{
    Body, CurveDef, EntityId, Face, Loop, Plane, Point2, Point3, Profile, Segment, Sense,
    SurfaceDef, Tolerance, Turn, Vector3,
};

use crate::capability::{BooleanOperation, Capability, Limit};
use crate::error::KernelError;
use crate::extrude::extrude_on;
use crate::fuse::{FuseOptions, Selection, fuse_region, general_fuse};
use crate::solid_boolean::combine_bodies;
use crate::tessellate::{is_closed, tessellate};
use crate::validate::validate;

pub(super) use super::trim_offset_2d::erode_profile_trimmed;
use super::trim_offset_2d::{
    body_aabb, dilate_polygon_2d, expand_polygon_per_edge, signed_area_2d, unit_2d,
};
use super::{Adjacency, SolidAssembler, find_face, is_pure_planar};

// -------------------------------------------------------------------------------------------------
// 1. Exact 3D wall-slab local offset trimming for stepped brackets & ribbed pockets
// -------------------------------------------------------------------------------------------------

const MAX_LOCAL_TRIM_3D_FACES: usize = 32;

/// Hollow a planar or planar-cylindrical 3D solid by building exact mitered inward wall slabs for
/// every kept face and subtracting them from an open-extended copy of `body`, cleanly trimming
/// local offset self-intersections on thin steps, narrow ribs, and concave corners while refusing
/// curvature collapse and macroscopic wall-through-wall collapse.
pub(super) fn shell_with_local_trimming(
    body: &Body,
    open_set: &BTreeSet<EntityId>,
    wall: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    validate_trim_candidates(body, open_set, -wall, tolerance)?;
    let orig_vol = crate::mass::volume(body);
    let min_vol = tolerance.linear().powi(3).max(1e-9);
    if !(orig_vol.is_finite() && orig_vol > min_vol) {
        return Err(KernelError::Degenerate {
            what: "solid body has non-positive volume",
        });
    }

    let adj = Adjacency::build(body);
    let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    let open_ext = wall;

    // 1. Build the starting cavity solid: `body` extended outward across every open face so open
    //    pockets punch cleanly through the open boundary without coplanar grazing.
    let initial_cavity = build_open_extended_stock(body, open_set, open_ext, tolerance)?;
    let mut cavity_shells: Vec<Body> = split_into_single_shell_bodies(&initial_cavity);

    // 2. Build each kept face's exact inward mitered wall slab(s), merging overlapping slabs that
    //    lie on the same carrier plane (e.g., split decks on either side of a narrow rib) so they
    //    carve cleanly in one cut without coplanar grazing, and subtract each slab per shell.
    let mut planar_groups: Vec<(Point3, Vector3, bool, Vec<Body>)> = Vec::new();
    let mut seen_cyls: Vec<(Point3, Vector3, f64, Sense, f64, f64)> = Vec::new();
    let mut other_slabs: Vec<(bool, Body)> = Vec::new();
    for face in &faces {
        if open_set.contains(&face.id) {
            continue;
        }
        let Some(surf) = body.surface(face.surface) else {
            return Err(KernelError::InvalidTopology {
                check: "missing face surface",
            });
        };
        match surf {
            SurfaceDef::Plane { origin, normal } => {
                let (has_concave_ext, slabs) = build_planar_wall_slabs(
                    body, face, *origin, *normal, open_set, &adj, wall, open_ext, true, tolerance,
                )?;
                let outward = normal.normalized().unwrap_or(*normal) * face.sense.sign();
                let plane_tol = tolerance.linear().max(1e-5) * 10.0;
                if let Some((_, _, group_ext, group_slabs)) =
                    planar_groups.iter_mut().find(|(po, pn, _, _)| {
                        pn.dot(outward) >= 1.0 - 1e-6 && (*origin - *po).dot(*pn).abs() <= plane_tol
                    })
                {
                    *group_ext |= has_concave_ext;
                    group_slabs.extend(slabs);
                } else {
                    planar_groups.push((*origin, outward, has_concave_ext, slabs));
                }
            }
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            } => {
                let ax = axis.normalized().ok_or(KernelError::Degenerate {
                    what: "zero cylinder axis",
                })?;
                let (mut cz0, mut cz1) = (f64::INFINITY, f64::NEG_INFINITY);
                for c in face.loops.iter().flat_map(|l| &l.coedges) {
                    if let Some(e) = body.edge(c.edge)
                        && let Some(cv) = body.curve(e.curve)
                    {
                        for s in 0..=4 {
                            let z = (cv.point_at(s as f64 / 4.0) - *origin).dot(ax);
                            cz0 = cz0.min(z);
                            cz1 = cz1.max(z);
                        }
                    }
                }
                let cyl_tol = tolerance.linear().max(1e-5) * 16.0;
                let dup_cyl = seen_cyls.iter().any(|&(o0, ax0, r0, s0, z0, z1)| {
                    if s0 != face.sense || (r0 - *radius).abs() > cyl_tol {
                        return false;
                    }
                    let dot = ax.dot(ax0);
                    if dot.abs() < 1.0 - 1e-6 {
                        return false;
                    }
                    let d_o = *origin - o0;
                    let perp = d_o - ax0 * d_o.dot(ax0);
                    if perp.length() > cyl_tol {
                        return false;
                    }
                    let oz = d_o.dot(ax0);
                    let (a0, a1) = if dot >= 0.0 {
                        (cz0 + oz, cz1 + oz)
                    } else {
                        (-cz1 + oz, -cz0 + oz)
                    };
                    (a0 - z0).abs() <= cyl_tol && (a1 - z1).abs() <= cyl_tol
                });
                if !dup_cyl {
                    seen_cyls.push((*origin, ax, *radius, face.sense, cz0, cz1));
                    let slab = build_cylinder_wall_slab(
                        body, face, *origin, *axis, *radius, open_set, &adj, wall, open_ext,
                        tolerance,
                    )?;
                    other_slabs.push((false, slab));
                }
            }
            _ => {
                return Err(KernelError::unsupported(
                    Capability::Boolean(BooleanOperation::Removal),
                    "3D local offset trimming supports planar and cylindrical faces",
                ));
            }
        }
    }

    let mut deferred_slabs: Vec<(bool, Body)> = Vec::new();
    for (_, _, has_ext, group_slabs) in planar_groups {
        for merged in merge_overlapping_slabs(group_slabs, tolerance) {
            deferred_slabs.push((has_ext, merged));
        }
    }
    deferred_slabs.extend(other_slabs);
    // Process concave-extended merged deck slabs first so narrow ribs are severed cleanly into
    // isolated shells that their own side slabs then delete without touching the base cavity.
    deferred_slabs.sort_by_key(|(has_ext, _)| !*has_ext);

    for (_, slab) in deferred_slabs {
        let mut next_shells: Vec<Body> = Vec::new();
        for shell_body in &cavity_shells {
            if let Some(updated) = subtract_body_allowing_disjoint(shell_body, &slab, tolerance)? {
                next_shells.extend(split_into_single_shell_bodies(&updated));
            }
        }
        if next_shells.is_empty() {
            return Err(KernelError::Degenerate {
                what: "wall is thicker than the body: local trimming left no cavity",
            });
        }
        cavity_shells = next_shells;
    }

    let cav_vol: f64 = cavity_shells.iter().map(crate::mass::volume).sum();
    if !cav_vol.is_finite() || cav_vol <= min_vol {
        return Err(KernelError::Degenerate {
            what: "wall is thicker than the body: no cavity remains",
        });
    }

    // 3. Assemble closed hollow (`Outer + Void(s)`) when `open_set` is empty and all cavities sit
    //    strictly inside `body`, otherwise subtract each cavity shell from `body`.
    let shelled = if open_set.is_empty()
        && cavity_shells
            .iter()
            .all(|cav| super::inner_stays_inside_body(body, cav, &BTreeSet::new(), tolerance))
    {
        let mut b = SolidAssembler::new(tolerance);
        let owner = b.builder.id();
        b.append_body_shell(body, Some(cadio_model::SolidBoundary::Outer(owner)))?;
        for cav in &cavity_shells {
            b.append_body_shell(cav, Some(cadio_model::SolidBoundary::Void(owner)))?;
        }
        let mut assembled = b.finish(cadio_model::BodyKind::Solid);
        crate::pcurve::fill_pcurves(&mut assembled);
        if validate(&assembled).is_ok()
            && tessellate(&assembled, tolerance).is_ok_and(|tris| is_closed(&tris))
        {
            assembled
        } else {
            let mut cur = body.clone();
            for cav in &cavity_shells {
                cur = general_fuse(&cur, cav, BooleanOperation::Removal, tolerance)?.body;
            }
            cur
        }
    } else {
        let mut cur = body.clone();
        for cav in &cavity_shells {
            cur = if is_pure_planar(&cur) && is_pure_planar(cav) {
                combine_bodies(&cur, cav, BooleanOperation::Removal, tolerance).or_else(|_| {
                    general_fuse(&cur, cav, BooleanOperation::Removal, tolerance).map(|r| r.body)
                })?
            } else {
                general_fuse(&cur, cav, BooleanOperation::Removal, tolerance)?.body
            };
        }
        cur
    };

    validate(&shelled).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;
    let tris = tessellate(&shelled, tolerance)?;
    if !is_closed(&tris) {
        return Err(KernelError::InvalidTopology {
            check: "trimmed shell mesh is not watertight",
        });
    }
    let shell_vol = crate::mass::volume(&shelled);
    if !shell_vol.is_finite() || shell_vol <= min_vol || shell_vol >= orig_vol - min_vol {
        return Err(KernelError::Degenerate {
            what: "wall is thicker than the body: cavity removed no valid material",
        });
    }
    Ok(shelled)
}

/// Outwardly offset a concave planar 3D solid by `distance > 0`, trimming local groove/slot
/// self-intersections cleanly via exact complement erosion inside a conservatively padded stock:
/// `offset_outward(B, +d) = Complement(EnvBox \ (B U U_i outward_slab(F_i)))`.
pub(super) fn outward_offset_with_local_trimming(
    body: &Body,
    distance: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if !is_pure_planar(body)
        || !(distance.is_finite() && distance > 0.0)
        || body.face_count() > MAX_LOCAL_TRIM_3D_FACES
    {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            "outward local offset trimming requires a bounded planar solid and positive distance",
        ));
    }
    let orig_vol = crate::mass::volume(body);
    let Some((mut env_lo, mut env_hi)) = body_aabb(body) else {
        return Err(KernelError::Degenerate {
            what: "solid body has no vertices",
        });
    };

    // Build all mitered outward wall slabs first so the enclosing complement stock is sized from
    // the full conservative bounds of `body` and every mitered slab (orientation-independent, e.g.
    // 45-degree rotated solids whose convex corners shift by `sqrt(2) * distance` along world axes).
    let adj = Adjacency::build(body);
    let empty_open = BTreeSet::new();
    let mut planar_groups: Vec<(Point3, Vector3, Vec<Body>)> = Vec::new();
    let plane_tol = tolerance.linear().max(1e-5) * 10.0;
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) else {
            return Err(KernelError::Degenerate {
                what: "expected planar face",
            });
        };
        let outward = normal.normalized().unwrap_or(*normal) * face.sense.sign();
        let (_, slabs) = build_planar_wall_slabs(
            body,
            face,
            *origin,
            *normal,
            &empty_open,
            &adj,
            distance,
            0.0,
            false,
            tolerance,
        )?;
        if let Some((_, _, group_slabs)) = planar_groups.iter_mut().find(|(po, pn, _)| {
            pn.dot(outward) >= 1.0 - 1e-6 && (*origin - *po).dot(*pn).abs() <= plane_tol
        }) {
            group_slabs.extend(slabs);
        } else {
            planar_groups.push((*origin, outward, slabs));
        }
    }

    let mut slabs: Vec<Body> = Vec::new();
    for (_, _, group_slabs) in planar_groups {
        slabs.extend(merge_overlapping_slabs(group_slabs, tolerance));
    }
    for slab in &slabs {
        if let Some((s_lo, s_hi)) = body_aabb(slab) {
            for axis in 0..3 {
                env_lo[axis] = env_lo[axis].min(s_lo[axis]);
                env_hi[axis] = env_hi[axis].max(s_hi[axis]);
            }
        }
    }
    // Pad the complement stock strictly beyond all mitered slabs so no slab or body face is
    // coplanar with the outer stock boundary at any 3D orientation.
    let margin = distance.max(tolerance.linear() * 100.0);
    let outer_lo = [env_lo[0] - margin, env_lo[1] - margin, env_lo[2] - margin];
    let outer_hi = [env_hi[0] + margin, env_hi[1] + margin, env_hi[2] + margin];
    let env_plane = Plane::new(
        Point3::new(
            0.5 * (outer_lo[0] + outer_hi[0]),
            0.5 * (outer_lo[1] + outer_hi[1]),
            0.5 * (outer_lo[2] + outer_hi[2]),
        ),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let outer_box = extrude_on(
        &Profile::rectangle(outer_hi[0] - outer_lo[0], outer_hi[1] - outer_lo[1]),
        env_plane,
        Limit::offset(0.5 * (outer_hi[2] - outer_lo[2])),
        Limit::offset(0.5 * (outer_hi[2] - outer_lo[2])),
        tolerance,
    )?;

    // Carve `body` and every outward mitered slab out of `outer_box`. The resulting void shell
    // inside `air` is the exact inward-facing boundary of `body U U_i slab_i`.
    slabs.sort_by(|a, b| crate::mass::volume(b).total_cmp(&crate::mass::volume(a)));
    let mut air = subtract_body_allowing_disjoint(&outer_box, body, tolerance)?.ok_or(
        KernelError::Degenerate {
            what: "complement stock collapsed when carving base body",
        },
    )?;
    for slab in &slabs {
        air = subtract_body_allowing_disjoint(&air, slab, tolerance)?.ok_or(
            KernelError::Degenerate {
                what: "complement stock collapsed when carving outward slab",
            },
        )?;
    }

    // Invert every shell strictly inside `outer_box`: `Void` shells become `Outer` boundaries of
    // the expanded solid, and any trapped interior `Outer` air pockets become `Void` cavities.
    let env_eps = margin * 0.25;
    let is_env_shell = |sub: &Body| -> bool {
        body_aabb(sub).is_some_and(|(lo, hi)| {
            (0..3).all(|a| {
                (lo[a] - outer_lo[a]).abs() <= env_eps && (hi[a] - outer_hi[a]).abs() <= env_eps
            })
        })
    };
    let mut assembler = SolidAssembler::new(tolerance);
    let owner = assembler.builder.id();
    let mut added_outer = 0usize;
    for shell in &air.shells {
        if shell.faces.is_empty() {
            continue;
        }
        let sub = super::extract_shell_subbody(&air, shell);
        if is_env_shell(&sub) {
            continue;
        }
        let role = if matches!(shell.boundary, Some(cadio_model::SolidBoundary::Void(_))) {
            added_outer += 1;
            Some(cadio_model::SolidBoundary::Outer(owner))
        } else {
            Some(cadio_model::SolidBoundary::Void(owner))
        };
        assembler.append_body_shell_oriented(&sub, role, true)?;
    }
    if added_outer == 0 {
        return Err(KernelError::Degenerate {
            what: "outward offset complement produced no outer solid shell",
        });
    }
    let mut out = assembler.finish(cadio_model::BodyKind::Solid);
    crate::pcurve::fill_pcurves(&mut out);

    validate(&out).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;
    let tris = tessellate(&out, tolerance)?;
    if !is_closed(&tris) {
        return Err(KernelError::InvalidTopology {
            check: "outward trimmed offset mesh is not watertight",
        });
    }
    let new_vol = crate::mass::volume(&out);
    if !new_vol.is_finite() || new_vol <= orig_vol + tolerance.linear().powi(3) {
        return Err(KernelError::Degenerate {
            what: "outward offset failed to expand solid volume",
        });
    }
    Ok(out)
}

fn validate_trim_candidates(
    body: &Body,
    open_set: &BTreeSet<EntityId>,
    signed_offset: f64,
    tolerance: Tolerance,
) -> Result<(), KernelError> {
    if body.face_count() > MAX_LOCAL_TRIM_3D_FACES {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            "3D local offset trimming exceeds face complexity budget",
        ));
    }
    let min_r = tolerance.linear().max(1e-6);
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        if open_set.contains(&face.id) {
            if !matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. })) {
                return Err(KernelError::unsupported(
                    Capability::Boolean(BooleanOperation::Removal),
                    "local offset trimming requires planar open faces",
                ));
            }
            continue;
        }
        match body.surface(face.surface) {
            Some(SurfaceDef::Plane { normal, .. }) => {
                if normal.normalized().is_none() {
                    return Err(KernelError::Degenerate {
                        what: "plane normal is zero",
                    });
                }
            }
            Some(SurfaceDef::Cylinder {
                origin,
                axis,
                radius,
            }) => {
                let new_r = *radius + face.sense.sign() * signed_offset;
                if !new_r.is_finite() || new_r <= min_r {
                    return Err(KernelError::Degenerate {
                        what: "cylinder offset collapses radius to zero or negative",
                    });
                }
                if !cylinder_is_full_revolution(body, face, *origin, *axis, *radius, tolerance) {
                    return Err(KernelError::unsupported(
                        Capability::Boolean(BooleanOperation::Removal),
                        "partial-sector cylindrical face is outside 3D local slab trimming closure",
                    ));
                }
            }
            _ => {
                return Err(KernelError::unsupported(
                    Capability::Boolean(BooleanOperation::Removal),
                    "3D local offset trimming supports planar and cylindrical faces",
                ));
            }
        }
    }
    Ok(())
}

fn build_open_extended_stock(
    body: &Body,
    open_set: &BTreeSet<EntityId>,
    open_ext: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if open_set.is_empty() {
        return Ok(body.clone());
    }
    let open_vec: Vec<EntityId> = open_set.iter().copied().collect();
    if let Ok(shifted) = crate::direct::offset_faces(body, &open_vec, open_ext)
        && validate(&shifted).is_ok()
    {
        return Ok(shifted);
    }
    let mut stock = body.clone();
    let adj = Adjacency::build(body);
    let empty = BTreeSet::new();
    for &fid in open_set {
        let Some(face) = find_face(body, fid) else {
            continue;
        };
        let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) else {
            continue;
        };
        let (_, cap_slabs) = build_planar_wall_slabs(
            body, face, *origin, *normal, &empty, &adj, open_ext, 0.0, false, tolerance,
        )?;
        for cap_slab in cap_slabs {
            stock = combine_bodies(&stock, &cap_slab, BooleanOperation::Union, tolerance).or_else(
                |_| {
                    general_fuse(&stock, &cap_slab, BooleanOperation::Union, tolerance)
                        .map(|r| r.body)
                },
            )?;
        }
    }
    Ok(stock)
}

fn split_into_single_shell_bodies(body: &Body) -> Vec<Body> {
    let has_void = body
        .shells
        .iter()
        .any(|s| matches!(s.boundary, Some(cadio_model::SolidBoundary::Void(_))));
    if has_void {
        return vec![body.clone()];
    }
    let non_empty: Vec<&cadio_model::Shell> =
        body.shells.iter().filter(|s| !s.faces.is_empty()).collect();
    if non_empty.len() <= 1 {
        return vec![body.clone()];
    }
    non_empty
        .into_iter()
        .map(|s| super::extract_shell_subbody(body, s))
        .collect()
}

fn merge_overlapping_slabs(slabs: Vec<Body>, tolerance: Tolerance) -> Vec<Body> {
    if slabs.len() <= 1 {
        return slabs;
    }
    let pad = tolerance.linear() * 4.0;
    let mut active = slabs;
    loop {
        let mut merged_any = false;
        'outer: for i in 0..active.len() {
            let Some((a_lo, a_hi)) = body_aabb(&active[i]) else {
                continue;
            };
            for j in (i + 1)..active.len() {
                let Some((b_lo, b_hi)) = body_aabb(&active[j]) else {
                    continue;
                };
                let disjoint = a_hi[0] + pad < b_lo[0]
                    || b_hi[0] + pad < a_lo[0]
                    || a_hi[1] + pad < b_lo[1]
                    || b_hi[1] + pad < a_lo[1]
                    || a_hi[2] + pad < b_lo[2]
                    || b_hi[2] + pad < a_lo[2];
                if disjoint {
                    continue;
                }
                if let Ok(united) =
                    combine_bodies(&active[i], &active[j], BooleanOperation::Union, tolerance)
                        .or_else(|_| {
                            general_fuse(&active[i], &active[j], BooleanOperation::Union, tolerance)
                                .map(|r| r.body)
                        })
                    && validate(&united).is_ok()
                {
                    active.remove(j);
                    active[i] = united;
                    merged_any = true;
                    break 'outer;
                }
            }
        }
        if !merged_any {
            break;
        }
    }
    active
}

fn subtract_body_allowing_disjoint(
    stock: &Body,
    tool: &Body,
    tolerance: Tolerance,
) -> Result<Option<Body>, KernelError> {
    let pad = tolerance.linear() * 4.0;
    if let (Some((a_lo, a_hi)), Some((b_lo, b_hi))) = (body_aabb(stock), body_aabb(tool))
        && (a_hi[0] + pad < b_lo[0]
            || b_hi[0] + pad < a_lo[0]
            || a_hi[1] + pad < b_lo[1]
            || b_hi[1] + pad < a_lo[1]
            || a_hi[2] + pad < b_lo[2]
            || b_hi[2] + pad < a_lo[2])
    {
        return Ok(Some(stock.clone()));
    }
    if is_pure_planar(stock)
        && is_pure_planar(tool)
        && let Ok(res) = combine_bodies(stock, tool, BooleanOperation::Removal, tolerance)
    {
        return if res.face_count() == 0 || crate::mass::volume(&res) <= tolerance.linear().powi(3) {
            Ok(None)
        } else {
            Ok(Some(res))
        };
    }
    match fuse_region(
        stock,
        tool,
        Selection::Set(BooleanOperation::Removal),
        FuseOptions::default(),
        tolerance,
    )? {
        Some(res) => {
            if res.body.face_count() == 0
                || crate::mass::volume(&res.body) <= tolerance.linear().powi(3)
            {
                Ok(None)
            } else {
                Ok(Some(res.body))
            }
        }
        None => Ok(None),
    }
}

/// Build the exact extruded wall slab(s) for a planar face `face`:
/// - When `inward == true`: extrudes from the face plane inward by `thickness`, extending
///   in-plane edges across concave neighbors by the exact miter offset `wall * tan(alpha / 2)`
///   and across open neighbors by `open_ext`.
/// - When `inward == false`: extrudes outward by `thickness`, extending across convex neighbors
///   by `thickness * tan(alpha / 2)`.
#[allow(clippy::too_many_arguments)]
fn build_planar_wall_slabs(
    body: &Body,
    face: &Face,
    origin: Point3,
    normal: Vector3,
    open_set: &BTreeSet<EntityId>,
    adj: &Adjacency,
    thickness: f64,
    open_ext: f64,
    inward: bool,
    tolerance: Tolerance,
) -> Result<(bool, Vec<Body>), KernelError> {
    let unit_n = normal.normalized().ok_or(KernelError::Degenerate {
        what: "plane normal is zero",
    })?;
    let outward = unit_n * face.sense.sign();
    let (right, mut up) = CurveDef::basis(outward);
    if right.cross(up).dot(outward) < 0.0 {
        up = up * -1.0;
    }
    let outer_loop = face.outer_loop().ok_or(KernelError::Degenerate {
        what: "planar face has no outer loop",
    })?;

    let mut holes: Vec<Vec<Segment>> = Vec::new();
    for (li, loop_) in face.loops.iter().enumerate() {
        let is_hole = if face.states_holes() {
            loop_.internal
        } else {
            li > 0
        };
        if !is_hole {
            continue;
        }
        holes.extend(eroded_internal_opening_holes(
            body, face, loop_, origin, outward, right, up, open_set, adj, thickness, inward,
            tolerance,
        )?);
    }

    // Exact circular cap slab (single or split-arc rim) avoids polygon chord slivers around
    // convex perpendicular bosses (never fires when bordering open or concave walls).
    if inward && holes.is_empty() && !outer_loop.coedges.is_empty() {
        let c_tol = tolerance.linear().max(1e-5) * 16.0;
        let mut cap_circ: Option<(Point3, f64)> = None;
        let mut span_sum = 0.0_f64;
        let all_circ = outer_loop.coedges.iter().all(|c| {
            let Some(e) = body.edge(c.edge) else {
                return false;
            };
            let Some(CurveDef::Circle {
                centre,
                radius,
                span,
                ..
            }) = body.curve(e.curve)
            else {
                return false;
            };
            let Some(nid) = adj
                .edge_faces
                .get(&c.edge)
                .and_then(|fs| fs.iter().find(|&&fid| fid != face.id))
                .copied()
            else {
                return false;
            };
            if open_set.contains(&nid) {
                return false;
            }
            let Some(nface) = find_face(body, nid) else {
                return false;
            };
            let Some(SurfaceDef::Cylinder { axis, .. }) = body.surface(nface.surface) else {
                return false;
            };
            if nface.sense != Sense::Forward
                || axis
                    .normalized()
                    .is_none_or(|ax| ax.dot(outward).abs() < 1.0 - 1e-5)
            {
                return false;
            }
            match cap_circ {
                Some((c0, r0))
                    if c0.distance(*centre) <= c_tol && (r0 - *radius).abs() <= c_tol =>
                {
                    span_sum += span.abs();
                    true
                }
                None => {
                    cap_circ = Some((*centre, *radius));
                    span_sum += span.abs();
                    true
                }
                _ => false,
            }
        });
        if all_circ
            && let Some((centre, radius)) = cap_circ
            && (span_sum - std::f64::consts::TAU).abs() <= 1e-3
        {
            let pad = (thickness * 0.05).min(0.1);
            let half = 0.5 * (thickness + pad);
            let plane = Plane::new(centre + outward * (0.5 * (pad - thickness)), outward, right);
            let slab = extrude_on(
                &Profile::circle(radius + pad),
                plane,
                Limit::offset(half),
                Limit::offset(half),
                tolerance,
            )?;
            return Ok((false, vec![slab]));
        }
    }

    // Collect outer-loop edges in guaranteed CCW order (material on the left) with exact per-edge extensions.
    let (outer_poly, outer_exts, has_concave_ext) = extract_loop_with_extensions(
        body, face, outer_loop, origin, outward, right, up, open_set, adj, thickness, open_ext,
        inward, tolerance,
    )?;

    // For outward slabs, overlap `body` inward by a small `eps` so every sequential `Union` has
    // genuine 3D volumetric overlap instead of zero-thickness coplanar grazing.
    let overlap = if inward {
        0.0
    } else {
        (thickness * 0.02).min(0.05)
    };
    let total_h = thickness + overlap;
    let half = 0.5 * total_h;
    let mid_origin = if inward {
        origin + outward * (-half)
    } else {
        origin + outward * (0.5 * (thickness - overlap))
    };
    let plane = Plane::new(mid_origin, outward, right);
    let below = Limit::offset(half);
    let above = Limit::offset(half);

    if let Ok(expanded_outer) = expand_polygon_per_edge(&outer_poly, &outer_exts, thickness)
        && let Ok(mut profile) = Profile::polyline(&expanded_outer)
    {
        if !holes.is_empty() {
            profile = profile.with_holes(holes.clone());
        }
        if let Ok(body_slab) = extrude_on(&profile, plane, below, above, tolerance) {
            return Ok((has_concave_ext, vec![body_slab]));
        }
    }

    // Exact 2D trimmed outward dilation when asymmetric/notch extensions locally cross (e.g., a
    // narrow concave groove on a C-shaped side wall).
    if let Some(dilated) = dilate_polygon_2d(&outer_poly, &outer_exts)
        && let Ok(mut profile) = Profile::polyline(&dilated)
    {
        if !holes.is_empty() {
            profile = profile.with_holes(holes.clone());
        }
        if let Ok(body_slab) = extrude_on(&profile, plane, below, above, tolerance) {
            return Ok((has_concave_ext, vec![body_slab]));
        }
    }

    // Fallback: emit base face prism plus one clean rectangular extension prism per extended edge.
    let mut slabs = Vec::new();
    let mut base_profile = Profile::polyline(&outer_poly).map_err(|_| KernelError::Degenerate {
        what: "base wall slab profile is invalid",
    })?;
    if !holes.is_empty() {
        base_profile = base_profile.with_holes(holes);
    }
    slabs.push(extrude_on(&base_profile, plane, below, above, tolerance)?);

    let n = outer_poly.len();
    for i in 0..n {
        let ext = outer_exts[i];
        if ext <= 1e-9 {
            continue;
        }
        let a = outer_poly[i];
        let b = outer_poly[(i + 1) % n];
        let Some(dir) = unit_2d(a, b) else {
            continue;
        };
        let out_n = Point2::new(dir.y, -dir.x);
        let pad_a = outer_exts[(i + n - 1) % n];
        let pad_b = outer_exts[(i + 1) % n];
        let a_ext = Point2::new(a.x - dir.x * pad_a, a.y - dir.y * pad_a);
        let b_ext = Point2::new(b.x + dir.x * pad_b, b.y + dir.y * pad_b);
        let strip = [
            a_ext,
            Point2::new(a_ext.x + out_n.x * ext, a_ext.y + out_n.y * ext),
            Point2::new(b_ext.x + out_n.x * ext, b_ext.y + out_n.y * ext),
            b_ext,
        ];
        if let Ok(strip_profile) = Profile::polyline(&strip)
            && let Ok(strip_body) = extrude_on(&strip_profile, plane, below, above, tolerance)
        {
            slabs.push(strip_body);
        }
    }
    Ok((has_concave_ext, slabs))
}

#[allow(clippy::too_many_arguments)]
fn extract_loop_with_extensions(
    body: &Body,
    face: &Face,
    loop_: &Loop,
    origin: Point3,
    outward: Vector3,
    right: Vector3,
    up: Vector3,
    open_set: &BTreeSet<EntityId>,
    adj: &Adjacency,
    thickness: f64,
    open_ext: f64,
    inward: bool,
    tolerance: Tolerance,
) -> Result<(Vec<Point2>, Vec<f64>, bool), KernelError> {
    let project = |p: Point3| {
        let d = p - origin;
        Point2::new(d.dot(right), d.dot(up))
    };
    let mut raw_segs: Vec<(Point2, Point2, Point3, Point3, Option<EntityId>)> = Vec::new();
    for coedge in &loop_.coedges {
        let edge = body.edge(coedge.edge).ok_or(KernelError::InvalidTopology {
            check: "missing edge in planar loop",
        })?;
        let curve = body.curve(edge.curve).ok_or(KernelError::InvalidTopology {
            check: "missing curve in planar loop",
        })?;
        let neighbor_id = adj
            .edge_faces
            .get(&coedge.edge)
            .and_then(|fs| fs.iter().find(|&&fid| fid != face.id))
            .copied();
        let forward = coedge.sense == Sense::Forward;
        match curve {
            CurveDef::Line { .. } => {
                let p0 = curve.point_at(if forward { 0.0 } else { 1.0 });
                let p1 = curve.point_at(if forward { 1.0 } else { 0.0 });
                let a = project(p0);
                let b = project(p1);
                if a.distance(b) > 1e-10 {
                    raw_segs.push((a, b, p0, p1, neighbor_id));
                }
            }
            CurveDef::Circle { span, .. } => {
                let steps = ((span.abs() / 0.15).ceil() as usize).clamp(8, 64);
                for s in 0..steps {
                    let t0 = s as f64 / steps as f64;
                    let t1 = (s + 1) as f64 / steps as f64;
                    let (u0, u1) = if forward {
                        (t0, t1)
                    } else {
                        (1.0 - t0, 1.0 - t1)
                    };
                    let p0 = curve.point_at(u0);
                    let p1 = curve.point_at(u1);
                    let a = project(p0);
                    let b = project(p1);
                    if a.distance(b) > 1e-10 {
                        raw_segs.push((a, b, p0, p1, neighbor_id));
                    }
                }
            }
            _ => {
                return Err(KernelError::unsupported(
                    Capability::Boolean(BooleanOperation::Removal),
                    "planar slab trimming requires line or arc edges",
                ));
            }
        }
    }
    if raw_segs.len() < 3 {
        return Err(KernelError::Degenerate {
            what: "planar loop has fewer than 3 edges",
        });
    }
    let raw_poly: Vec<Point2> = raw_segs.iter().map(|s| s.0).collect();
    if signed_area_2d(&raw_poly) < 0.0 {
        raw_segs.reverse();
        for seg in &mut raw_segs {
            std::mem::swap(&mut seg.0, &mut seg.1);
            std::mem::swap(&mut seg.2, &mut seg.3);
        }
    }
    let _ = tolerance;
    let poly: Vec<Point2> = raw_segs.iter().map(|s| s.0).collect();
    let mut has_concave_ext = false;
    let mut exts: Vec<f64> = Vec::with_capacity(raw_segs.len());
    for s in &raw_segs {
        let (ext, is_concave) = edge_extension_distance(
            body, face.id, s.4, outward, s.2, s.3, open_set, thickness, open_ext, inward,
        )?;
        has_concave_ext |= is_concave;
        exts.push(ext);
    }
    Ok((poly, exts, has_concave_ext))
}

#[allow(clippy::too_many_arguments)]
fn edge_extension_distance(
    body: &Body,
    face_id: EntityId,
    neighbor_id: Option<EntityId>,
    face_outward: Vector3,
    p0: Point3,
    p1: Point3,
    open_set: &BTreeSet<EntityId>,
    thickness: f64,
    open_ext: f64,
    inward: bool,
) -> Result<(f64, bool), KernelError> {
    let Some(nid) = neighbor_id else {
        return Ok((0.0, false));
    };
    if inward && open_set.contains(&nid) {
        return Ok((open_ext, false));
    }
    let Some(nface) = find_face(body, nid) else {
        return Ok((0.0, false));
    };
    let Some(nsurf) = body.surface(nface.surface) else {
        return Ok((0.0, false));
    };
    let mid = p0.midpoint(p1);
    let n_other = super::surface_normal_at(nsurf, nface.sense, mid);
    let Some(n_other) = n_other.normalized() else {
        return Ok((0.0, false));
    };
    let Some(edge_dir) = (p1 - p0).normalized() else {
        return Ok((0.0, false));
    };
    // Outward-from-face vector lying in `face`'s plane (for CCW winding around `face_outward`).
    let out_in_plane = edge_dir.cross(face_outward);
    let side = out_in_plane.dot(n_other);
    let want_miter = if inward { side < -1e-6 } else { side > 1e-6 };
    if !want_miter {
        if !inward && side < -1e-6 {
            // Extend outward slab slightly across concave edges into the interior of `body`
            // so complement subtraction never grazes coplanar concave floor/wall faces.
            return Ok(((thickness * 0.02).min(0.05), false));
        }
        return Ok((0.0, false));
    }
    let cos_a = face_outward.dot(n_other).clamp(-1.0, 1.0);
    // An extruded square-ended wall slab extended by `thickness * (1 - cos_a) / sin_a` stays
    // strictly inside the adjacent offset half-space iff `cos_a >= 0` (dihedral >= 90 deg,
    // `ext <= thickness`). Refuse acute mitered corners (`cos_a < 0`) explicitly instead of
    // silently clamping or overhanging past the neighboring offset plane.
    if cos_a < -1e-4 {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            "acute mitered dihedral angle (< 90 deg) is outside local slab trimming closure",
        ));
    }
    // At a 90° inward concave corner, both incident faces cover the exact same miter square
    // (`wall x wall`). Assigning the miter square to only one face (`face_id < nid`) eliminates
    // redundant coplanar-grazing subtractions while covering the exact same corner volume.
    if inward && cos_a.abs() <= 1e-4 && face_id > nid {
        return Ok((0.0, false));
    }
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();
    if sin_a <= 1e-6 {
        return Ok((0.0, false));
    }
    let ext = thickness * (1.0 - cos_a) / sin_a;
    Ok((ext, inward))
}

/// Return CW inward-eroded opening loop(s) in `face`'s 2D basis for an internal loop:
/// - When `inward == true`: keeps protruding boss rims (`+outward`) so cavities enter wide bosses.
/// - When `inward == false`: keeps recessed through-hole / pocket rims (`-outward`) so outward
///   slabs shrink wide openings instead of sealing them shut.
#[allow(clippy::too_many_arguments)]
fn eroded_internal_opening_holes(
    body: &Body,
    face: &Face,
    loop_: &Loop,
    origin: Point3,
    outward: Vector3,
    right: Vector3,
    up: Vector3,
    open_set: &BTreeSet<EntityId>,
    adj: &Adjacency,
    wall: f64,
    inward: bool,
    tolerance: Tolerance,
) -> Result<Vec<Vec<Segment>>, KernelError> {
    let mut expected_count = 0usize;
    let mut opposite_count = 0usize;
    let mut common_cyl: Option<(Point3, Vector3, f64)> = None;
    let mut all_cyl = !loop_.coedges.is_empty();
    let mut cyl_span_sum = 0.0_f64;
    let sign_check = if inward { 1.0 } else { -1.0 };
    let z_tol = tolerance.linear().max(1e-5) * 16.0;
    for coedge in &loop_.coedges {
        let Some(nid) = adj
            .edge_faces
            .get(&coedge.edge)
            .and_then(|fs| fs.iter().find(|&&fid| fid != face.id))
            .copied()
        else {
            return Ok(Vec::new());
        };
        let Some(nface) = find_face(body, nid) else {
            return Ok(Vec::new());
        };
        let Some(nsurf) = body.surface(nface.surface) else {
            return Ok(Vec::new());
        };
        let Some(edge) = body.edge(coedge.edge) else {
            return Ok(Vec::new());
        };
        let Some(curve) = body.curve(edge.curve) else {
            return Ok(Vec::new());
        };
        let has_expected_side = nface.loops.iter().flat_map(|l| &l.coedges).any(|c| {
            body.edge(c.edge).is_some_and(|e| {
                e.vertices.iter().any(|&v| {
                    body.vertex(v).is_some_and(|vp| {
                        (vp.point - origin).dot(outward) * sign_check > tolerance.linear() * 10.0
                    })
                })
            })
        });
        if !has_expected_side {
            opposite_count += 1;
            continue;
        }
        expected_count += 1;
        if inward && open_set.contains(&nid) {
            return Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Removal),
                "open face on internal boss loop is outside local slab trimming closure",
            ));
        }
        // Uniform erosion by `wall` is exact only when every opening wall meets `face`
        // perpendicularly (`n_other · outward == 0`). Refuse sloped/tapered opening walls
        // explicitly rather than cutting an altered opening into the deck slab.
        let mid = curve.point_at(0.5);
        let Some(n_other) = super::surface_normal_at(nsurf, nface.sense, mid).normalized() else {
            return Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Removal),
                "degenerate internal opening wall normal is outside local slab trimming closure",
            ));
        };
        if n_other.dot(outward).abs() > 1e-4 {
            return Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Removal),
                "non-perpendicular internal opening wall is outside local slab trimming closure",
            ));
        }
        if let (
            SurfaceDef::Cylinder {
                origin: co,
                axis,
                radius,
            },
            CurveDef::Circle { span, .. },
        ) = (nsurf, curve)
            && ((inward && nface.sense == Sense::Forward)
                || (!inward && nface.sense == Sense::Reversed))
            && let Some(ax) = axis.normalized()
            && ax.dot(outward).abs() >= 1.0 - 1e-5
        {
            if let Some((co0, ax0, r0)) = common_cyl {
                let d_orig = *co - co0;
                let perp = d_orig - ax0 * d_orig.dot(ax0);
                if (*radius - r0).abs() <= z_tol
                    && ax.dot(ax0).abs() >= 1.0 - 1e-6
                    && perp.length() <= z_tol
                {
                    cyl_span_sum += span.abs();
                } else {
                    all_cyl = false;
                }
            } else {
                common_cyl = Some((*co, ax, *radius));
                cyl_span_sum += span.abs();
            }
        } else {
            all_cyl = false;
        }
    }
    if expected_count == 0 {
        return Ok(Vec::new());
    }
    if opposite_count > 0 {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            "mixed-direction internal opening loop is outside local slab trimming closure",
        ));
    }
    if all_cyl
        && let Some((co, _axis, radius)) = common_cyl
        && (cyl_span_sum - std::f64::consts::TAU).abs() <= 1e-3
    {
        let inner_r = radius - wall;
        if inner_r <= tolerance.linear() * 10.0 {
            return Ok(Vec::new());
        }
        let d = co - origin;
        let cx = d.dot(right);
        let cy = d.dot(up);
        let start = Point2::new(cx + inner_r, cy);
        return Ok(vec![vec![Segment::Arc {
            centre: Point2::new(cx, cy),
            radius: inner_r,
            from: start,
            to: start,
            turn: Turn::Cw,
        }]]);
    }
    // General planar internal opening (straight and/or circular arc segments): sample into a 2D
    // polygon and erode inward by `wall`.
    let project = |p: Point3| {
        let d = p - origin;
        Point2::new(d.dot(right), d.dot(up))
    };
    let mut pts = Vec::new();
    for coedge in &loop_.coedges {
        let Some(edge) = body.edge(coedge.edge) else {
            return Ok(Vec::new());
        };
        let Some(curve) = body.curve(edge.curve) else {
            return Ok(Vec::new());
        };
        let forward = coedge.sense == Sense::Forward;
        match curve {
            CurveDef::Line { .. } => {
                let p = curve.point_at(if forward { 0.0 } else { 1.0 });
                pts.push(project(p));
            }
            CurveDef::Circle { span, .. } => {
                let steps = ((span.abs() / 0.15).ceil() as usize).clamp(8, 64);
                for s in 0..steps {
                    let t = s as f64 / steps as f64;
                    let u = if forward { t } else { 1.0 - t };
                    pts.push(project(curve.point_at(u)));
                }
            }
            _ => {
                return Err(KernelError::unsupported(
                    Capability::Boolean(BooleanOperation::Removal),
                    "internal opening loop requires line or circular arc edges",
                ));
            }
        }
    }
    let sagitta = (wall * 1e-3).max(tolerance.linear());
    let Some(eroded_loops) = erode_profile_trimmed(&pts, wall, sagitta) else {
        return Ok(Vec::new());
    };
    let mut out_holes = Vec::with_capacity(eroded_loops.len());
    for mut eroded in eroded_loops {
        // Hole loops in `Profile::with_holes` run CW (negative signed area).
        if signed_area_2d(&eroded) > 0.0 {
            eroded.reverse();
        }
        let segs: Vec<Segment> = (0..eroded.len())
            .map(|i| Segment::Line {
                from: eroded[i],
                to: eroded[(i + 1) % eroded.len()],
            })
            .collect();
        out_holes.push(segs);
    }
    Ok(out_holes)
}

/// Check that `face` (together with any co-axial sibling cylinder faces of the same radius,
/// sense, and axial span) forms a complete 360-degree revolution with clean circular rims at both
/// ends — rejecting partial-sector cylinders (e.g. quarter-cylinder rounded corners) so we never
/// fabricate an annular 360-degree internal wall.
fn cylinder_is_full_revolution(
    body: &Body,
    face: &Face,
    origin: Point3,
    axis: Vector3,
    radius: f64,
    tolerance: Tolerance,
) -> bool {
    let Some(ax) = axis.normalized() else {
        return false;
    };
    let z_tol = tolerance.linear().max(1e-5) * 16.0;
    let face_z_span = |f: &Face| -> Option<(f64, f64)> {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for c in f.loops.iter().flat_map(|l| &l.coedges) {
            let e = body.edge(c.edge)?;
            let cv = body.curve(e.curve)?;
            for s in 0..=4 {
                let z = (cv.point_at(s as f64 / 4.0) - origin).dot(ax);
                lo = lo.min(z);
                hi = hi.max(z);
            }
        }
        (lo.is_finite() && hi.is_finite() && hi - lo > tolerance.linear()).then_some((lo, hi))
    };
    let Some((z_min, z_max)) = face_z_span(face) else {
        return false;
    };

    let mut lo_span = 0.0_f64;
    let mut hi_span = 0.0_f64;
    let mut seen_edges: BTreeSet<u64> = BTreeSet::new();
    for other in body.shells.iter().flat_map(|s| &s.faces) {
        let Some(SurfaceDef::Cylinder {
            origin: o2,
            axis: a2,
            radius: r2,
        }) = body.surface(other.surface)
        else {
            continue;
        };
        if (r2 - radius).abs() > z_tol {
            continue;
        }
        let Some(ax2) = a2.normalized() else {
            continue;
        };
        let dot = ax.dot(ax2);
        if dot.abs() < 1.0 - 1e-6 {
            continue;
        }
        // Check co-axiality and matching radial side.
        let d_orig = *o2 - origin;
        let perp = d_orig - ax * d_orig.dot(ax);
        if perp.length() > z_tol {
            continue;
        }
        if other.sense != face.sense {
            continue;
        }
        let Some((oz0, oz1)) = face_z_span(other) else {
            continue;
        };
        if (oz0 - z_min).abs() > z_tol || (oz1 - z_max).abs() > z_tol {
            continue;
        }
        for c in other.loops.iter().flat_map(|l| &l.coedges) {
            if !seen_edges.insert(c.edge.value()) {
                continue;
            }
            let Some(e) = body.edge(c.edge) else {
                return false;
            };
            let Some(cv) = body.curve(e.curve) else {
                return false;
            };
            match cv {
                CurveDef::Circle {
                    centre,
                    normal,
                    radius: cr,
                    span,
                    ..
                } => {
                    let cn = normal.normalized().unwrap_or(*normal);
                    if cn.dot(ax).abs() < 1.0 - 1e-5 || (cr - radius).abs() > z_tol {
                        return false;
                    }
                    let zc = (*centre - origin).dot(ax);
                    if (zc - z_min).abs() <= z_tol {
                        lo_span += span.abs();
                    } else if (zc - z_max).abs() <= z_tol {
                        hi_span += span.abs();
                    } else {
                        return false;
                    }
                }
                CurveDef::Line { direction, .. } => {
                    let ld = direction.normalized().unwrap_or(*direction);
                    if ld.dot(ax).abs() < 1.0 - 1e-5 {
                        return false;
                    }
                }
                _ => return false,
            }
        }
    }
    let tau = std::f64::consts::TAU;
    (lo_span - tau).abs() <= 1e-3 && (hi_span - tau).abs() <= 1e-3
}

#[allow(clippy::too_many_arguments)]
fn build_cylinder_wall_slab(
    body: &Body,
    face: &Face,
    origin: Point3,
    axis: Vector3,
    radius: f64,
    open_set: &BTreeSet<EntityId>,
    adj: &Adjacency,
    wall: f64,
    open_ext: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let ax = axis.normalized().ok_or(KernelError::Degenerate {
        what: "zero cylinder axis",
    })?;
    let mut z_min = f64::INFINITY;
    let mut z_max = f64::NEG_INFINITY;
    let mut ext_lo = 0.0_f64;
    let mut ext_hi = 0.0_f64;

    for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
        let Some(edge) = body.edge(coedge.edge) else {
            continue;
        };
        let Some(curve) = body.curve(edge.curve) else {
            continue;
        };
        for step in 0..=4 {
            let z = (curve.point_at(step as f64 / 4.0) - origin).dot(ax);
            z_min = z_min.min(z);
            z_max = z_max.max(z);
        }
    }
    if !(z_min.is_finite() && z_max.is_finite()) || z_max - z_min <= tolerance.linear() {
        return Err(KernelError::Degenerate {
            what: "cylindrical face has zero axial span",
        });
    }
    for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
        let Some(edge) = body.edge(coedge.edge) else {
            continue;
        };
        let Some(curve) = body.curve(edge.curve) else {
            continue;
        };
        let z_mid = (curve.point_at(0.5) - origin).dot(ax);
        let at_lo = (z_mid - z_min).abs() <= tolerance.linear() * 16.0;
        let at_hi = (z_mid - z_max).abs() <= tolerance.linear() * 16.0;
        if !at_lo && !at_hi {
            continue;
        }
        let neighbor = adj
            .edge_faces
            .get(&coedge.edge)
            .and_then(|fs| fs.iter().find(|&&fid| fid != face.id))
            .copied();
        if let Some(nid) = neighbor {
            let extra = if open_set.contains(&nid) {
                open_ext
            } else if face.sense == Sense::Reversed {
                // Extend internal bore sleeves at concave rims where material continues axially.
                // External bosses omit this extension because the adjacent deck slab already
                // carves `z_min - wall .. z_min` with the matching `radius - wall` opening.
                let is_concave = find_face(body, nid)
                    .and_then(|nf| body.surface(nf.surface).map(|ns| (nf, ns)))
                    .is_some_and(|(nf, ns)| {
                        let nn = super::surface_normal_at(ns, nf.sense, curve.point_at(0.5));
                        if at_lo {
                            nn.dot(ax) > 0.5
                        } else {
                            nn.dot(ax) < -0.5
                        }
                    });
                if is_concave { wall } else { 0.0 }
            } else {
                0.0
            };
            if at_lo {
                ext_lo = ext_lo.max(extra);
            }
            if at_hi {
                ext_hi = ext_hi.max(extra);
            }
        }
    }

    let z0 = z_min - ext_lo;
    let z1 = z_max
        + ext_hi
        + if face.sense == Sense::Forward {
            (wall * 0.05).min(0.1)
        } else {
            0.0
        };
    let z_mid = 0.5 * (z0 + z1);
    let half = 0.5 * (z1 - z0);
    let (right, _) = CurveDef::basis(ax);
    let plane = Plane::new(origin + ax * z_mid, ax, right);

    if face.sense == Sense::Reversed {
        // Internal bore: solid cylinder of radius `radius + wall`.
        let profile = Profile::circle(radius + wall);
        extrude_on(
            &profile,
            plane,
            Limit::offset(half),
            Limit::offset(half),
            tolerance,
        )
    } else {
        // External cylindrical boss: hollow tube `[radius - wall, radius]`.
        let inner_r = radius - wall;
        if inner_r <= tolerance.linear() * 10.0 {
            return Err(KernelError::Degenerate {
                what: "cylinder offset collapses radius to zero or negative",
            });
        }
        let outer_r = radius + (wall * 0.1).min(0.1);
        let start = Point2::new(inner_r, 0.0);
        let hole = vec![Segment::Arc {
            centre: Point2::new(0.0, 0.0),
            radius: inner_r,
            from: start,
            to: start,
            turn: Turn::Cw,
        }];
        let profile = Profile::circle(outer_r).with_holes(vec![hole]);
        extrude_on(
            &profile,
            plane,
            Limit::offset(half),
            Limit::offset(half),
            tolerance,
        )
    }
}
