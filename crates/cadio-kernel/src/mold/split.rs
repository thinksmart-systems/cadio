//! Watertight core/cavity mold-block splitting via `cadio_kernel::fuse::general_fuse`
//! with closed-form volume conservation (`|V_core + V_cavity + V_part - V_block| <= 1e-5 * V_block`).

use std::collections::BTreeMap;

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, DraftAnalysisReport, Edge, EntityId, Face,
    Loop, MoldBlockSpec, MoldSplitSpec, Plane, Point2, Point3, Profile, Shell, SurfaceDef,
    SurfaceRef, Tolerance, Vector3, Vertex, validate_pull_direction,
};

use crate::capability::{BooleanOperation, Capability, Limit};
use crate::error::KernelError;
use crate::extrude::extrude_on;
use crate::fuse::{general_fuse, split_solid_by_sheet};
use crate::mass;
use crate::mold::draft_analysis::analyze_draft_undercuts;
use crate::mold::parting::{
    PartingLoop, body_tight_aabb, build_parting_surface, extract_parting_loops,
};
use crate::mold::shrinkage::apply_shrinkage;
use crate::pcurve;
use crate::spatial::Aabb3;
use crate::validate::validate;

/// Complete validated output of [`split_mold_block`].
#[derive(Clone, Debug, PartialEq)]
pub struct MoldSplitResult {
    /// Lower (`-pull`) mold core solid, validated closed manifold.
    pub core_body: Body,
    /// Upper (`+pull`) mold cavity solid, validated closed manifold.
    pub cavity_body: Body,
    /// Shrinkage-compensated part solid used to carve the mold.
    pub part_scaled: Body,
    /// Enclosing mold block solid prior to parting & cavity subtraction.
    pub mold_block: Body,
    /// Constructed parting surface sheet (`BodyKind::Sheet`).
    pub parting_surface: Body,
    /// Extracted closed parting loops.
    pub parting_loops: Vec<PartingLoop>,
    /// Pull-direction draft and undercut analysis of the shrinkage-compensated part.
    pub draft_report: DraftAnalysisReport,
    /// Exact volume of `core_body`.
    pub core_volume: f64,
    /// Exact volume of `cavity_body`.
    pub cavity_volume: f64,
    /// Exact volume of `part_scaled`.
    pub part_scaled_volume: f64,
    /// Exact volume of `mold_block`.
    pub mold_block_volume: f64,
    /// Closed-form volume conservation residual `|V_core + V_cavity + V_part_scaled - V_block|`.
    pub volume_conservation_error: f64,
}

/// Split an enclosing mold block around `part` into watertight validated `core_body` and
/// `cavity_body` solids using `cadio_kernel::fuse::general_fuse`.
///
/// Pipeline:
/// 1. Validate pull direction, draft threshold, shrinkage spec, and mold-block spec.
/// 2. Optionally apply isotropic or anisotropic shrinkage compensation (`apply_shrinkage`).
/// 3. Run `analyze_draft_undercuts`; refuse parts with true geometric straight-pull undercuts.
/// 4. Validate positive wall clearance between `part_scaled` and `mold_block` on all 6 faces.
/// 5. Extract closed parting loops and build the ruled/planar parting surface sheet.
/// 6. Split `mold_block` by `parting_surface` (`split_solid_by_sheet` / `general_fuse`) and
///    subtract `part_scaled` from each half via `general_fuse`, reassigning any interior core/cavity
///    plug shells (e.g. hollow drafted housings) to the mating half via `general_fuse` Union.
/// 7. Validate both `core_body` and `cavity_body` via [`validate`] and enforce closed-form volume
///    conservation `|V_core + V_cavity + V_part_scaled - V_mold_block| <= 1e-5 * V_mold_block`.
pub fn split_mold_block(
    part: &Body,
    spec: &MoldSplitSpec,
    tolerance: Tolerance,
) -> Result<MoldSplitResult, KernelError> {
    if part.kind != BodyKind::Solid {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            "mold_split requires a closed solid part body",
        ));
    }
    if part.shells.is_empty() || part.face_count() == 0 {
        return Err(KernelError::Degenerate {
            what: "solid part has no faces for mold splitting",
        });
    }
    spec.validate().map_err(|_| KernelError::Degenerate {
        what: "invalid mold split specification",
    })?;
    let pull_arr =
        validate_pull_direction(spec.pull_direction).map_err(|_| KernelError::Degenerate {
            what: "pull direction must be finite and non-zero",
        })?;
    let pull = Vector3::new(pull_arr[0], pull_arr[1], pull_arr[2]);

    // 1. Optional thermal shrinkage compensation.
    let part_scaled = if let Some(shrink) = spec.shrinkage {
        let origin = spec.shrinkage_origin.map(|o| Point3::new(o[0], o[1], o[2]));
        apply_shrinkage(part, shrink, origin, tolerance)?.body
    } else {
        part.clone()
    };

    // 2. Exact draft & undercut analysis.
    let draft_report =
        analyze_draft_undercuts(&part_scaled, pull, spec.min_draft_angle_deg, tolerance)?;
    if draft_report.undercut_count > 0 {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            format!(
                "part contains {} straight-pull undercut face(s) {:?}; straight-pull mold split refused",
                draft_report.undercut_count, draft_report.undercut_face_ids
            ),
        ));
    }

    // 3. Construct enclosing mold block and strictly verify positive clearance on all 6 faces.
    let part_aabb = body_tight_aabb(&part_scaled)?;
    if let Some(z) = spec.parting_plane_z {
        let (part_pull_min, part_pull_max) =
            body_pull_extent_with_aabb(&part_scaled, &part_aabb, pull);
        let z_tol = (tolerance.linear() * 100.0).max(1e-4);
        if z < part_pull_min - z_tol || z > part_pull_max + z_tol {
            return Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Removal),
                format!(
                    "explicit parting_plane_z ({z:.4}) lies outside part pull extent [{part_pull_min:.4}, {part_pull_max:.4}]"
                ),
            ));
        }
    }
    let (mold_block, block_aabb, block_pull_min, block_pull_max) =
        build_and_verify_mold_block(&part_scaled, &part_aabb, pull, spec.block, tolerance)?;

    // 4. Extract closed parting loops and build parting surface sheet.
    let parting_loops = extract_parting_loops(
        &part_scaled,
        pull,
        &draft_report,
        spec.parting_plane_z,
        tolerance,
    )?;
    let parting_surface = build_parting_surface(
        &parting_loops,
        pull,
        &block_aabb,
        spec.parting_plane_z,
        tolerance,
    )?;

    // 5. Split mold block cleanly along parting surface via Wave 2B cellular boolean engine.
    let upper_half =
        split_solid_by_sheet(&mold_block, &parting_surface, true, false, tolerance)?.body;
    let lower_half =
        split_solid_by_sheet(&mold_block, &parting_surface, false, true, tolerance)?.body;

    // 6. Subtract part from each mold half using `general_fuse`.
    let upper_carved = subtract_if_overlapping(&upper_half, &part_scaled, tolerance)?;
    let lower_carved = subtract_if_overlapping(&lower_half, &part_scaled, tolerance)?;

    // 7. Reassign any disconnected interior plug shells (e.g. hollow drafted housings/cups)
    //    to the mating mold half so both core and cavity are single connected watertight solids.
    let (cavity_body, core_body) = reconcile_mold_halves(
        upper_carved,
        lower_carved,
        pull,
        block_pull_min,
        block_pull_max,
        tolerance,
    )?;

    validate(&cavity_body).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;
    validate(&core_body).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;

    let core_volume = mass::try_volume(&core_body)?;
    let cavity_volume = mass::try_volume(&cavity_body)?;
    let part_scaled_volume = mass::try_volume(&part_scaled)?;
    let mold_block_volume = mass::try_volume(&mold_block)?;

    let volume_conservation_error =
        (core_volume + cavity_volume + part_scaled_volume - mold_block_volume).abs();
    if volume_conservation_error > 1e-5 * mold_block_volume {
        return Err(KernelError::InvalidTopology {
            check: "mold block closed-form volume conservation",
        });
    }

    Ok(MoldSplitResult {
        core_body,
        cavity_body,
        part_scaled,
        mold_block,
        parting_surface,
        parting_loops,
        draft_report,
        core_volume,
        cavity_volume,
        part_scaled_volume,
        mold_block_volume,
        volume_conservation_error,
    })
}

fn build_and_verify_mold_block(
    part: &Body,
    part_aabb: &Aabb3,
    pull: Vector3,
    block_spec: MoldBlockSpec,
    tolerance: Tolerance,
) -> Result<(Body, Aabb3, f64, f64), KernelError> {
    let min_clearance = (tolerance.linear() * 100.0).max(1e-3);
    let (e1, e2) = CurveDef::basis(pull);

    // Measure part extents in pull-aligned frame `(e1, e2, pull)`.
    let mut pu_min = f64::INFINITY;
    let mut pu_max = f64::NEG_INFINITY;
    let mut pv_min = f64::INFINITY;
    let mut pv_max = f64::NEG_INFINITY;
    let mut pz_min = f64::INFINITY;
    let mut pz_max = f64::NEG_INFINITY;
    for v in &part.vertices {
        let p = Vector3::from(v.point);
        pu_min = pu_min.min(p.dot(e1));
        pu_max = pu_max.max(p.dot(e1));
        pv_min = pv_min.min(p.dot(e2));
        pv_max = pv_max.max(p.dot(e2));
        pz_min = pz_min.min(p.dot(pull));
        pz_max = pz_max.max(p.dot(pull));
    }
    for x in [part_aabb.min.x, part_aabb.max.x] {
        for y in [part_aabb.min.y, part_aabb.max.y] {
            for z in [part_aabb.min.z, part_aabb.max.z] {
                let p = Vector3::new(x, y, z);
                pu_min = pu_min.min(p.dot(e1));
                pu_max = pu_max.max(p.dot(e1));
                pv_min = pv_min.min(p.dot(e2));
                pv_max = pv_max.max(p.dot(e2));
                pz_min = pz_min.min(p.dot(pull));
                pz_max = pz_max.max(p.dot(pull));
            }
        }
    }

    match block_spec {
        MoldBlockSpec::Padding {
            pad_xy_mm,
            pad_z_plus_mm,
            pad_z_minus_mm,
        } => {
            if pad_xy_mm <= min_clearance
                || pad_z_plus_mm <= min_clearance
                || pad_z_minus_mm <= min_clearance
            {
                return Err(KernelError::Degenerate {
                    what: "mold block padding must provide positive wall clearance",
                });
            }
            let u0 = pu_min - pad_xy_mm;
            let u1 = pu_max + pad_xy_mm;
            let v0 = pv_min - pad_xy_mm;
            let v1 = pv_max + pad_xy_mm;
            let z0 = pz_min - pad_z_minus_mm;
            let z1 = pz_max + pad_z_plus_mm;
            let z_mid = 0.5 * (z0 + z1);
            let half_h = 0.5 * (z1 - z0);
            let plane = Plane {
                origin: Point3::new(pull.x * z_mid, pull.y * z_mid, pull.z * z_mid),
                normal: pull,
                x_axis: e1,
            };
            let profile = Profile::polyline(&[
                Point2::new(u0, v0),
                Point2::new(u1, v0),
                Point2::new(u1, v1),
                Point2::new(u0, v1),
            ])
            .map_err(|_| KernelError::Degenerate {
                what: "failed to construct mold block profile",
            })?;
            let block = extrude_on(
                &profile,
                plane,
                Limit::offset(half_h),
                Limit::offset(half_h),
                tolerance,
            )?;
            let aabb = body_tight_aabb(&block)?;
            Ok((block, aabb, z0, z1))
        }
        MoldBlockSpec::Bounds { min, max } => {
            // Strictly verify the part AABB lies inside `[min, max]` with positive clearance.
            let part_min = [part_aabb.min.x, part_aabb.min.y, part_aabb.min.z];
            let part_max = [part_aabb.max.x, part_aabb.max.y, part_aabb.max.z];
            let axes = ["X", "Y", "Z"];
            for i in 0..3 {
                if part_min[i] <= min[i] + min_clearance || part_max[i] >= max[i] - min_clearance {
                    return Err(KernelError::unsupported(
                        Capability::Boolean(BooleanOperation::Removal),
                        format!(
                            "part protrudes outside or has zero clearance to mold block along {} axis (part [{:.3}, {:.3}], block [{:.3}, {:.3}])",
                            axes[i], part_min[i], part_max[i], min[i], max[i]
                        ),
                    ));
                }
            }
            let z_mid = 0.5 * (min[2] + max[2]);
            let half_z = 0.5 * (max[2] - min[2]);
            let plane = Plane::xy().translated(Vector3::new(0.0, 0.0, z_mid));
            let profile = Profile::polyline(&[
                Point2::new(min[0], min[1]),
                Point2::new(max[0], min[1]),
                Point2::new(max[0], max[1]),
                Point2::new(min[0], max[1]),
            ])
            .map_err(|_| KernelError::Degenerate {
                what: "failed to construct explicit mold block bounds profile",
            })?;
            let block = extrude_on(
                &profile,
                plane,
                Limit::offset(half_z),
                Limit::offset(half_z),
                tolerance,
            )?;
            let aabb = Aabb3::new(
                Point3::new(min[0], min[1], min[2]),
                Point3::new(max[0], max[1], max[2]),
            );
            let mut b_zmin = f64::INFINITY;
            let mut b_zmax = f64::NEG_INFINITY;
            for v in &block.vertices {
                let pz = Vector3::from(v.point).dot(pull);
                b_zmin = b_zmin.min(pz);
                b_zmax = b_zmax.max(pz);
            }
            Ok((block, aabb, b_zmin, b_zmax))
        }
    }
}

/// Subtract `part` from `half` via `general_fuse` only when their interiors overlap positively;
/// returns `half` unchanged when `part` sits entirely on the opposite side of the parting surface.
fn subtract_if_overlapping(
    half: &Body,
    part: &Body,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let half_aabb = body_tight_aabb(half)?;
    let part_aabb = body_tight_aabb(part)?;
    let eps = tolerance.linear() * 10.0;
    // Check strict interior AABB overlap (merely touching across parting plane yields 0 overlap).
    let overlaps_strictly = half_aabb.max.x > part_aabb.min.x + eps
        && part_aabb.max.x > half_aabb.min.x + eps
        && half_aabb.max.y > part_aabb.min.y + eps
        && part_aabb.max.y > half_aabb.min.y + eps
        && half_aabb.max.z > part_aabb.min.z + eps
        && part_aabb.max.z > half_aabb.min.z + eps;
    if !overlaps_strictly {
        return Ok(half.clone());
    }
    let res = general_fuse(half, part, BooleanOperation::Removal, tolerance)?;
    Ok(res.body)
}

/// When carving a hollow drafted part (e.g. an inverted cup open on the parting plane) splits one
/// mold half into an exterior half + an interior core/cavity plug shell, union the interior plug
/// onto the opposing mold half so both core and cavity are single watertight solids.
fn reconcile_mold_halves(
    upper: Body,
    lower: Body,
    pull: Vector3,
    block_pull_min: f64,
    block_pull_max: f64,
    tolerance: Tolerance,
) -> Result<(Body, Body), KernelError> {
    let tol = (tolerance.linear() * 200.0).max(1e-3);
    let upper_shells = split_into_shell_bodies(&upper, tolerance)?;
    let lower_shells = split_into_shell_bodies(&lower, tolerance)?;

    let mut cavity_parts = Vec::new();
    let mut core_parts = Vec::new();

    for sub in upper_shells {
        let (_, z_max) = body_pull_extent(&sub, pull);
        if (z_max - block_pull_max).abs() <= tol {
            cavity_parts.push(sub);
        } else {
            core_parts.push(sub);
        }
    }
    for sub in lower_shells {
        let (z_min, _) = body_pull_extent(&sub, pull);
        if (z_min - block_pull_min).abs() <= tol {
            core_parts.push(sub);
        } else {
            cavity_parts.push(sub);
        }
    }

    let cavity = union_chain(cavity_parts, tolerance)?;
    let core = union_chain(core_parts, tolerance)?;
    Ok((cavity, core))
}

fn body_pull_extent_with_aabb(body: &Body, aabb: &Aabb3, pull: Vector3) -> (f64, f64) {
    let (mut z_min, mut z_max) = body_pull_extent(body, pull);
    for x in [aabb.min.x, aabb.max.x] {
        for y in [aabb.min.y, aabb.max.y] {
            for z in [aabb.min.z, aabb.max.z] {
                let pz = Vector3::new(x, y, z).dot(pull);
                z_min = z_min.min(pz);
                z_max = z_max.max(pz);
            }
        }
    }
    (z_min, z_max)
}

fn body_pull_extent(body: &Body, pull: Vector3) -> (f64, f64) {
    let mut z_min = f64::INFINITY;
    let mut z_max = f64::NEG_INFINITY;
    for v in &body.vertices {
        let z = Vector3::from(v.point).dot(pull);
        z_min = z_min.min(z);
        z_max = z_max.max(z);
    }
    (z_min, z_max)
}

fn union_chain(parts: Vec<Body>, tolerance: Tolerance) -> Result<Body, KernelError> {
    let mut iter = parts.into_iter();
    let mut acc = iter.next().ok_or(KernelError::Degenerate {
        what: "mold half vanished during split reconciliation",
    })?;
    for next in iter {
        acc = general_fuse(&acc, &next, BooleanOperation::Union, tolerance)?.body;
    }
    Ok(acc)
}

fn split_into_shell_bodies(body: &Body, tolerance: Tolerance) -> Result<Vec<Body>, KernelError> {
    if body.shells.len() <= 1 {
        return Ok(vec![body.clone()]);
    }
    let min_vol = tolerance.linear().powi(3) * 1e-3;
    let mut out = Vec::new();
    for shell in &body.shells {
        if shell.faces.is_empty() {
            continue;
        }
        let sub = extract_single_shell(body, shell, tolerance)?;
        let vol = mass::try_volume(&sub)?;
        if vol < -min_vol {
            return Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Removal),
                "mold split produced an enclosed negative-volume void shell inside a single mold half",
            ));
        }
        if vol > min_vol {
            out.push(sub);
        }
    }
    Ok(out)
}

fn extract_single_shell(
    source: &Body,
    shell: &Shell,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let mut builder = Builder::new();
    let mut surf_map: BTreeMap<usize, SurfaceRef> = BTreeMap::new();
    let mut surfaces: Vec<SurfaceDef> = Vec::new();
    let mut curve_map: BTreeMap<usize, CurveRef> = BTreeMap::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut vert_map: BTreeMap<u64, EntityId> = BTreeMap::new();
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut edge_map: BTreeMap<u64, EntityId> = BTreeMap::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut faces: Vec<Face> = Vec::with_capacity(shell.faces.len());

    for face in &shell.faces {
        let sref = if let Some(&sr) = surf_map.get(&face.surface.0) {
            sr
        } else {
            let s = source
                .surface(face.surface)
                .ok_or(KernelError::InvalidTopology {
                    check: "dangling surface in mold shell",
                })?;
            let sr = SurfaceRef(surfaces.len());
            surfaces.push(s.clone());
            surf_map.insert(face.surface.0, sr);
            sr
        };
        let mut loops = Vec::with_capacity(face.loops.len());
        for lp in &face.loops {
            let mut coedges = Vec::with_capacity(lp.coedges.len());
            for ce in &lp.coedges {
                let eid = if let Some(&mapped) = edge_map.get(&ce.edge.value()) {
                    mapped
                } else {
                    let e = source.edge(ce.edge).ok_or(KernelError::InvalidTopology {
                        check: "dangling edge in mold shell",
                    })?;
                    let cref = if let Some(&cr) = curve_map.get(&e.curve.0) {
                        cr
                    } else {
                        let c = source.curve(e.curve).ok_or(KernelError::InvalidTopology {
                            check: "dangling curve in mold shell",
                        })?;
                        let cr = CurveRef(curves.len());
                        curves.push(c.clone());
                        curve_map.insert(e.curve.0, cr);
                        cr
                    };
                    let mut new_vs = [EntityId::new(0); 2];
                    for (slot, &vid) in new_vs.iter_mut().zip(&e.vertices) {
                        if let Some(&mv) = vert_map.get(&vid.value()) {
                            *slot = mv;
                        } else {
                            let v = source.vertex(vid).ok_or(KernelError::InvalidTopology {
                                check: "dangling vertex in mold shell",
                            })?;
                            let nv = builder.id();
                            vert_map.insert(vid.value(), nv);
                            vertices.push(Vertex {
                                id: nv,
                                point: v.point,
                                tolerance: v.tolerance,
                            });
                            *slot = nv;
                        }
                    }
                    let ne = builder.id();
                    edge_map.insert(ce.edge.value(), ne);
                    edges.push(Edge {
                        id: ne,
                        curve: cref,
                        vertices: new_vs,
                        tolerance: e.tolerance,
                    });
                    ne
                };
                coedges.push(Coedge {
                    edge: eid,
                    sense: ce.sense,
                    pcurve: ce.pcurve.clone(),
                });
            }
            loops.push(Loop {
                coedges,
                internal: lp.internal,
                split: lp.split,
            });
        }
        faces.push(Face {
            id: builder.id(),
            surface: sref,
            sense: face.sense,
            loops,
            domain: face.domain,
            tolerance: face.tolerance,
        });
    }

    let mut out = Body {
        id: builder.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell::new(faces)],
        surfaces,
        curves,
        edges,
        vertices,
        tolerance,
    };
    pcurve::fill_pcurves(&mut out);
    Ok(out)
}
