//! Exact B-Rep cutter-envelope gouge checker for 2.5D, 3-axis, and indexed 5-axis toolpaths.
//!
//! Verifies every cutting move against all faces of the closed target solid `Body`, reporting exact
//! penetration depth and offending `FaceId` whenever a cutter violates `gouge_tolerance_mm`.

use std::collections::BTreeMap;

use cadio_model::{
    Body, FaceId, Point3, Sense, SurfaceDef, ToolKind, ToolSpec, ToolpathMove, Vector3,
};

use crate::classify::OwnedFaceDistance;
use crate::spatial::Aabb3;
use crate::surface_eval::SurfaceEval;
use crate::tessellate::tessellate_faces;

use super::CamError;

/// One detected gouge violation along a toolpath.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GougeHit {
    pub move_index: usize,
    pub face_id: FaceId,
    pub penetration_mm: f64,
}

/// Aggregate result of B-Rep gouge verification across a toolpath.
#[derive(Clone, Debug, PartialEq)]
pub struct GougeCheckReport {
    pub gouge_count: usize,
    pub max_gouge_mm: f64,
    pub sample_count: usize,
}

#[derive(Clone, Copy, Debug)]
struct SolidTri {
    a: Point3,
    b: Point3,
    c: Point3,
    face_id: FaceId,
    aabb: Aabb3,
    /// `true` when this triangle belongs to a curved face with an exact [`OwnedFaceDistance`] oracle.
    has_exact_curved: bool,
}

#[derive(Clone, Debug)]
struct CylinderHoleInfo {
    face_id: FaceId,
    origin: Point3,
    axis: Vector3,
    radius: f64,
    z_min: f64,
    z_max: f64,
    chord_sagitta: f64,
}

struct CurvedFaceInfo {
    face_id: FaceId,
    sense: Sense,
    oracle: OwnedFaceDistance,
    /// Conservative face AABB enclosing the true curved surface (`tri_aabb` expanded by `sagitta_bound`).
    expanded_aabb: Aabb3,
    /// Conservative upper bound on tessellation chord/surface sagitta for this curved face.
    sagitta_bound: f64,
}

struct NearestSurfaceHit {
    distance: f64,
    face_id: FaceId,
    point: Point3,
    /// Signed distance along outward face normal when the closest point lies in the interior of
    /// an exact curved face within `sagitta_bound + tol` (positive = outside, negative = inside).
    curved_sliver_signed: Option<f64>,
}

/// Precomputed exact B-Rep + solid containment query engine for CAM gouge verification.
pub struct BRepGougeChecker {
    body_bounds: Aabb3,
    tris: Vec<SolidTri>,
    /// Concave interior cylindrical bores (`Sense::Reversed`) for exact drill-cycle clearance checks.
    cylindrical_holes: Vec<CylinderHoleInfo>,
    /// Exact trimmed-surface + rim-curve distance oracles for every curved face on the body.
    curved_faces: Vec<CurvedFaceInfo>,
}

impl BRepGougeChecker {
    /// Build a deterministic gouge checker over `body`.
    pub fn build(body: &Body) -> Result<Self, CamError> {
        let face_meshes = tessellate_faces(body, body.tolerance).map_err(|err| {
            CamError::UnsupportedGeometry {
                reason: format!("failed to prepare B-Rep faces for gouge check: {err}"),
            }
        })?;

        let mut tris = Vec::new();
        let mut bounds: Option<Aabb3> = None;
        let mut face_aabbs: BTreeMap<FaceId, Aabb3> = BTreeMap::new();
        let mut face_tri_indices: BTreeMap<FaceId, Vec<usize>> = BTreeMap::new();

        for (entity_id, face_tris) in face_meshes {
            let face_id = FaceId::from_entity(entity_id);
            for tri in face_tris {
                let ab = tri.b - tri.a;
                let ac = tri.c - tri.a;
                let Some(_normal) = ab.cross(ac).normalized() else {
                    continue;
                };
                let Some(aabb) = Aabb3::from_points([tri.a, tri.b, tri.c]) else {
                    continue;
                };
                bounds = Some(match bounds {
                    None => aabb,
                    Some(acc) => acc.union(aabb),
                });
                face_aabbs
                    .entry(face_id)
                    .and_modify(|acc| *acc = acc.union(aabb))
                    .or_insert(aabb);
                let idx = tris.len();
                face_tri_indices.entry(face_id).or_default().push(idx);
                tris.push(SolidTri {
                    a: tri.a,
                    b: tri.b,
                    c: tri.c,
                    face_id,
                    aabb,
                    has_exact_curved: false,
                });
            }
        }

        let mut body_bounds = bounds.ok_or_else(|| CamError::UnsupportedGeometry {
            reason: "solid body has no non-degenerate faces for gouge verification".to_owned(),
        })?;

        let linear_tol = body.tolerance.linear().max(1e-7);
        let mut cylindrical_holes = Vec::new();
        let mut curved_faces = Vec::new();

        for shell in &body.shells {
            for face in &shell.faces {
                let Some(surface) = body.surfaces.get(face.surface.0) else {
                    continue;
                };
                let fid = face.face_id();

                if !matches!(surface, SurfaceDef::Plane { .. })
                    && let Some(oracle) = OwnedFaceDistance::new(body, face, body.tolerance)
                {
                    let indices = face_tri_indices.get(&fid).map(Vec::as_slice).unwrap_or(&[]);
                    let sagitta_bound =
                        estimate_curved_sagitta(surface, &tris, indices, linear_tol);
                    let expanded_aabb = face_aabbs
                        .get(&fid)
                        .map(|aabb| aabb.expanded(sagitta_bound))
                        .unwrap_or_else(|| oracle.bounds());
                    body_bounds = body_bounds.union(expanded_aabb);
                    for &tri_idx in indices {
                        tris[tri_idx].has_exact_curved = true;
                    }
                    curved_faces.push(CurvedFaceInfo {
                        face_id: fid,
                        sense: face.sense,
                        oracle,
                        expanded_aabb,
                        sagitta_bound,
                    });
                }

                // Only interior concave bores (`face.sense == Sense::Reversed`) are holes;
                // exterior convex cylinder walls (`Sense::Forward`) bound solid material!
                if face.sense == Sense::Reversed
                    && let SurfaceDef::Cylinder {
                        origin,
                        axis,
                        radius,
                    } = surface
                    && let Some(unit_axis) = axis.normalized()
                {
                    let mut z_min = f64::INFINITY;
                    let mut z_max = f64::NEG_INFINITY;
                    let mut max_sagitta = 0.0_f64;
                    for tri in tris.iter().filter(|t| t.face_id == fid) {
                        for p in [tri.a, tri.b, tri.c] {
                            z_min = z_min.min(p.z);
                            z_max = z_max.max(p.z);
                        }
                        for (p0, p1) in [(tri.a, tri.b), (tri.b, tri.c), (tri.c, tri.a)] {
                            let mid = Point3::new(
                                0.5 * (p0.x + p1.x),
                                0.5 * (p0.y + p1.y),
                                0.5 * (p0.z + p1.z),
                            );
                            let rel = mid - *origin;
                            let perp = rel - unit_axis * rel.dot(unit_axis);
                            let sagitta = (*radius - perp.length()).max(0.0);
                            if sagitta > max_sagitta {
                                max_sagitta = sagitta;
                            }
                        }
                    }
                    if z_min.is_finite() && z_max.is_finite() && z_max > z_min {
                        cylindrical_holes.push(CylinderHoleInfo {
                            face_id: fid,
                            origin: *origin,
                            axis: unit_axis,
                            radius: *radius,
                            z_min,
                            z_max,
                            chord_sagitta: max_sagitta.min((*radius * 0.15).max(0.0)),
                        });
                    }
                }
            }
        }

        Ok(Self {
            body_bounds,
            tris,
            cylindrical_holes,
            curved_faces,
        })
    }

    /// Verify every cutting move in `moves` against the target solid within `gouge_tolerance_mm`.
    ///
    /// Refuses with [`CamError::GougeDetected`] on the first move that penetrates a protected
    /// surface beyond `gouge_tolerance_mm`.
    pub fn check_moves(
        &self,
        operation: &str,
        tool: &ToolSpec,
        moves: &[ToolpathMove],
        gouge_tolerance_mm: f64,
    ) -> Result<GougeCheckReport, CamError> {
        let mut max_gouge = 0.0_f64;
        let mut sample_count = 0usize;
        let mut prev: Option<[f64; 3]> = None;

        for (move_idx, mv) in moves.iter().enumerate() {
            match mv {
                ToolpathMove::Rapid { to } => {
                    match prev {
                        None => {
                            // First rapid move arrives from machine home above the workpiece;
                            // verify the target positioning point does not collide with the solid.
                            sample_count += 1;
                            if let Some((face_id, pen)) = self.check_cutter_at(
                                tool,
                                Point3::new(to[0], to[1], to[2]),
                                gouge_tolerance_mm,
                            ) {
                                if pen > max_gouge {
                                    max_gouge = pen;
                                }
                                if pen > gouge_tolerance_mm {
                                    return Err(CamError::GougeDetected {
                                        operation: operation.to_owned(),
                                        move_index: move_idx,
                                        face_id,
                                        penetration_mm: pen,
                                    });
                                }
                            }
                        }
                        Some(start) => {
                            self.check_linear_segment(
                                operation,
                                move_idx,
                                tool,
                                start,
                                *to,
                                gouge_tolerance_mm,
                                &mut max_gouge,
                                &mut sample_count,
                            )?;
                        }
                    }
                    prev = Some(*to);
                }
                ToolpathMove::IndexWorkPlane { .. } => {
                    prev = None;
                }
                ToolpathMove::Linear { to, .. } => {
                    let start = prev.unwrap_or(*to);
                    self.check_linear_segment(
                        operation,
                        move_idx,
                        tool,
                        start,
                        *to,
                        gouge_tolerance_mm,
                        &mut max_gouge,
                        &mut sample_count,
                    )?;
                    prev = Some(*to);
                }
                ToolpathMove::Arc {
                    to,
                    center_offset_ij,
                    clockwise,
                    ..
                } => {
                    let start = prev.unwrap_or(*to);
                    let cx = start[0] + center_offset_ij[0];
                    let cy = start[1] + center_offset_ij[1];
                    let arc_r = center_offset_ij[0].hypot(center_offset_ij[1]);
                    let tool_r = tool.radius_mm();
                    let swept_aabb = Aabb3::new(
                        Point3::new(
                            cx - arc_r - tool_r - gouge_tolerance_mm,
                            cy - arc_r - tool_r - gouge_tolerance_mm,
                            start[2].min(to[2]) - gouge_tolerance_mm,
                        ),
                        Point3::new(
                            cx + arc_r + tool_r + gouge_tolerance_mm,
                            cy + arc_r + tool_r + gouge_tolerance_mm,
                            start[2].max(to[2]) + tool.flute_length_mm + gouge_tolerance_mm,
                        ),
                    );
                    if swept_aabb.intersects(&self.body_bounds) {
                        let a0 = (start[1] - cy).atan2(start[0] - cx);
                        let a1 = (to[1] - cy).atan2(to[0] - cx);
                        let mut da = if *clockwise { a0 - a1 } else { a1 - a0 };
                        while da <= 1e-9 {
                            da += std::f64::consts::TAU;
                        }
                        let has_boundary_overlap =
                            self.tris.iter().any(|tri| tri.aabb.intersects(&swept_aabb))
                                || self
                                    .curved_faces
                                    .iter()
                                    .any(|cf| cf.expanded_aabb.intersects(&swept_aabb));
                        let mid_ang = if *clockwise {
                            a0 - da * 0.5
                        } else {
                            a0 + da * 0.5
                        };
                        let mid_pt = Point3::new(
                            cx + arc_r * mid_ang.cos(),
                            cy + arc_r * mid_ang.sin(),
                            0.5 * (start[2] + to[2]),
                        );
                        let wholly_embedded = !has_boundary_overlap
                            && (self.is_strictly_inside(
                                Point3::new(start[0], start[1], start[2]),
                                gouge_tolerance_mm,
                            ) || self.is_strictly_inside(mid_pt, gouge_tolerance_mm)
                                || self.is_strictly_inside(
                                    Point3::new(to[0], to[1], to[2]),
                                    gouge_tolerance_mm,
                                ));
                        if has_boundary_overlap || wholly_embedded {
                            let max_step = (tool_r * 0.5).clamp(0.05, 1.0);
                            let steps = (arc_r * da / max_step).ceil().max(4.0) as usize;
                            for s in 0..=steps {
                                let frac = s as f64 / steps as f64;
                                let ang = if *clockwise {
                                    a0 - da * frac
                                } else {
                                    a0 + da * frac
                                };
                                let cl = Point3::new(
                                    cx + arc_r * ang.cos(),
                                    cy + arc_r * ang.sin(),
                                    start[2] + (to[2] - start[2]) * frac,
                                );
                                sample_count += 1;
                                if let Some((face_id, pen)) =
                                    self.check_cutter_at(tool, cl, gouge_tolerance_mm)
                                {
                                    if pen > max_gouge {
                                        max_gouge = pen;
                                    }
                                    if pen > gouge_tolerance_mm {
                                        return Err(CamError::GougeDetected {
                                            operation: operation.to_owned(),
                                            move_index: move_idx,
                                            face_id,
                                            penetration_mm: pen,
                                        });
                                    }
                                }
                            }
                        }
                    }
                    prev = Some(*to);
                }
                ToolpathMove::Drill {
                    xy,
                    z_bottom,
                    r_plane,
                    ..
                } => {
                    // Under ISO 6983 `G98`, canned drill cycles traverse in XY at the active
                    // initial Z level (`prev.z`, or `r_plane` if higher / no prior position),
                    // rapid down to `r_plane`, drill to `z_bottom`, and retract back to `retract_z`.
                    let retract_z = prev.map_or(*r_plane, |p| p[2].max(*r_plane));
                    if let Some(p) = prev {
                        if (p[0] - xy[0]).hypot(p[1] - xy[1]) > 1e-9 {
                            self.check_linear_segment(
                                operation,
                                move_idx,
                                tool,
                                p,
                                [xy[0], xy[1], p[2]],
                                gouge_tolerance_mm,
                                &mut max_gouge,
                                &mut sample_count,
                            )?;
                        }
                        if p[2] > *r_plane + 1e-9 {
                            self.check_linear_segment(
                                operation,
                                move_idx,
                                tool,
                                [xy[0], xy[1], p[2]],
                                [xy[0], xy[1], *r_plane],
                                gouge_tolerance_mm,
                                &mut max_gouge,
                                &mut sample_count,
                            )?;
                        }
                    }
                    sample_count += 1;
                    if let Some((face_id, pen)) =
                        self.check_drill_cycle(tool, *xy, *z_bottom, *r_plane, gouge_tolerance_mm)
                    {
                        if pen > max_gouge {
                            max_gouge = pen;
                        }
                        if pen > gouge_tolerance_mm {
                            return Err(CamError::GougeDetected {
                                operation: operation.to_owned(),
                                move_index: move_idx,
                                face_id,
                                penetration_mm: pen,
                            });
                        }
                    }
                    prev = Some([xy[0], xy[1], retract_z]);
                }
            }
        }

        Ok(GougeCheckReport {
            gouge_count: 0,
            max_gouge_mm: max_gouge,
            sample_count,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn check_linear_segment(
        &self,
        operation: &str,
        move_idx: usize,
        tool: &ToolSpec,
        start: [f64; 3],
        to: [f64; 3],
        gouge_tolerance_mm: f64,
        max_gouge: &mut f64,
        sample_count: &mut usize,
    ) -> Result<(), CamError> {
        let r = tool.radius_mm();
        let swept_aabb = Aabb3::new(
            Point3::new(
                start[0].min(to[0]) - r - gouge_tolerance_mm,
                start[1].min(to[1]) - r - gouge_tolerance_mm,
                start[2].min(to[2]) - gouge_tolerance_mm,
            ),
            Point3::new(
                start[0].max(to[0]) + r + gouge_tolerance_mm,
                start[1].max(to[1]) + r + gouge_tolerance_mm,
                start[2].max(to[2]) + tool.flute_length_mm + gouge_tolerance_mm,
            ),
        );
        if !swept_aabb.intersects(&self.body_bounds) {
            return Ok(());
        }
        let has_boundary_overlap = self.tris.iter().any(|tri| tri.aabb.intersects(&swept_aabb))
            || self
                .curved_faces
                .iter()
                .any(|cf| cf.expanded_aabb.intersects(&swept_aabb));
        let mid = [
            0.5 * (start[0] + to[0]),
            0.5 * (start[1] + to[1]),
            0.5 * (start[2] + to[2]),
        ];
        let wholly_embedded = !has_boundary_overlap
            && (self.is_strictly_inside(
                Point3::new(start[0], start[1], start[2]),
                gouge_tolerance_mm,
            ) || self
                .is_strictly_inside(Point3::new(mid[0], mid[1], mid[2]), gouge_tolerance_mm)
                || self.is_strictly_inside(Point3::new(to[0], to[1], to[2]), gouge_tolerance_mm));
        if has_boundary_overlap || wholly_embedded {
            let seg_len = super::dist3(start, to);
            // Uncapped fine sampling: step <= min(r * 0.5, 1.0) so narrow raised
            // features (e.g. a 2 mm boss on a 1,000 mm pass) are never skipped!
            let max_step = (r * 0.5).clamp(0.05, 1.0);
            let steps = (seg_len / max_step).ceil().max(1.0) as usize;
            for s in 0..=steps {
                let t = s as f64 / steps as f64;
                let cl = Point3::new(
                    start[0] + (to[0] - start[0]) * t,
                    start[1] + (to[1] - start[1]) * t,
                    start[2] + (to[2] - start[2]) * t,
                );
                *sample_count += 1;
                if let Some((face_id, pen)) = self.check_cutter_at(tool, cl, gouge_tolerance_mm) {
                    if pen > *max_gouge {
                        *max_gouge = pen;
                    }
                    if pen > gouge_tolerance_mm {
                        return Err(CamError::GougeDetected {
                            operation: operation.to_owned(),
                            move_index: move_idx,
                            face_id,
                            penetration_mm: pen,
                        });
                    }
                }
            }
        }
        Ok(())
    }

    fn check_drill_cycle(
        &self,
        tool: &ToolSpec,
        xy: [f64; 2],
        z_bottom: f64,
        r_plane: f64,
        tol: f64,
    ) -> Option<(FaceId, f64)> {
        let tool_r = tool.radius_mm();
        let mut worst: Option<(FaceId, f64)> = None;
        let mut matched_holes: Vec<&CylinderHoleInfo> = Vec::new();

        // 1. Analytic radial clearance check against every overlapping vertical concave bore.
        for hole in &self.cylindrical_holes {
            if hole.axis.z.abs() < 0.999 {
                continue;
            }
            if r_plane <= hole.z_min + tol || z_bottom >= hole.z_max - tol {
                continue;
            }
            let dist_xy = (xy[0] - hole.origin.x).hypot(xy[1] - hole.origin.y);
            if dist_xy <= hole.radius.max(tool_r) + 1.0 {
                let radial_over = (dist_xy + tool_r) - hole.radius;
                if radial_over > tol {
                    return Some((hole.face_id, radial_over));
                }
                if worst.is_none_or(|(_, p)| radial_over.max(0.0) > p) {
                    worst = Some((hole.face_id, radial_over.max(0.0)));
                }
                matched_holes.push(hole);
            }
        }

        // 2. Always verify solid interior clearance along the full swept drill depth
        //    `[z_bottom, r_plane]` (catches solid cylinders, blind-hole floor punch-through,
        //    roof overhangs, coaxial pins, and partial concave arcs).
        let z_lo_probe = z_bottom.max(self.body_bounds.min.z);
        let z_hi_probe = r_plane.min(self.body_bounds.max.z);
        if z_hi_probe >= z_lo_probe {
            let z_step = (tool_r * 0.5).clamp(0.1, 1.0);
            let steps = ((z_hi_probe - z_lo_probe) / z_step).ceil().max(4.0) as usize;
            for s in 0..=steps {
                let z = z_lo_probe + (z_hi_probe - z_lo_probe) * (s as f64 / steps as f64);
                let center = Point3::new(xy[0], xy[1], z);
                if let Some((fid, d)) = self.interior_penetration(center, tol) {
                    return Some((fid, d));
                }

                // Inside a matched concave bore's axial span, inset rim probes by its exact
                // tessellation chord sagitta so exact-diameter drills never false-positive.
                let mut covered = false;
                let mut max_sagitta = 0.0_f64;
                for hole in &matched_holes {
                    if z >= hole.z_min - tol && z <= hole.z_max + tol {
                        covered = true;
                        max_sagitta = max_sagitta.max(hole.chord_sagitta);
                    }
                }
                let rim_r = if covered {
                    (tool_r - max_sagitta - tol).max(0.0)
                } else {
                    (tool_r - tol * 0.5).max(0.0)
                };
                if rim_r > 1e-6 {
                    for k in 0..8 {
                        let ang = (k as f64) * std::f64::consts::FRAC_PI_4;
                        let pt =
                            Point3::new(xy[0] + rim_r * ang.cos(), xy[1] + rim_r * ang.sin(), z);
                        if let Some((fid, d)) = self.interior_penetration(pt, tol) {
                            return Some((fid, d));
                        }
                    }
                }
            }
        }

        // 3. Swept-cylinder check against all non-bore faces (catches off-center walls,
        //    protruding bosses, and solid surfaces encroaching on the drill envelope).
        let z_env_lo = z_bottom + tol;
        let z_env_hi = r_plane.min(self.body_bounds.max.z + tol);
        if z_env_hi > z_env_lo
            && let Some(hit) = self.check_cylinder_envelope_filtered(
                xy[0],
                xy[1],
                tool_r,
                z_env_lo,
                z_env_hi,
                tol,
                &matched_holes,
            )
            && worst.is_none_or(|(_, p)| hit.1 > p)
        {
            worst = Some(hit);
        }

        worst
    }

    /// Check cutter envelope at cutter-location tip `cl` against the closed solid `body`.
    fn check_cutter_at(&self, tool: &ToolSpec, cl: Point3, tol: f64) -> Option<(FaceId, f64)> {
        let r = tool.radius_mm();
        let flute_top = cl.z + tool.flute_length_mm;
        // Quick AABB rejection when the entire cutter is outside the body's sagitta-expanded bounds.
        let cutter_aabb = Aabb3::new(
            Point3::new(cl.x - r - tol, cl.y - r - tol, cl.z - tol),
            Point3::new(cl.x + r + tol, cl.y + r + tol, flute_top + tol),
        );
        if !cutter_aabb.intersects(&self.body_bounds) {
            return None;
        }

        match tool.kind {
            ToolKind::BallEndMill => self.check_ball_end_at(cl, r, tool.flute_length_mm, tol),
            ToolKind::FlatEndMill | ToolKind::Drill => {
                self.check_flat_end_at(cl, r, tool.flute_length_mm, tol)
            }
        }
    }

    fn check_ball_end_at(
        &self,
        cl: Point3,
        r: f64,
        flute_len: f64,
        tol: f64,
    ) -> Option<(FaceId, f64)> {
        let center = Point3::new(cl.x, cl.y, cl.z + r);
        let mut worst: Option<(FaceId, f64)> = None;

        // 1. Exact ball-sphere check: planar faces are exact on their triangles, while every curved
        //    face whose sagitta-expanded AABB intersects `sphere_aabb` is queried directly via its
        //    exact B-Rep trimmed-surface + rim-curve distance oracle so convex chord sagitta can
        //    never hide a gouge and concave chord sagitta can never trigger a false positive.
        let sphere_aabb = Aabb3::new(
            Point3::new(center.x - r - tol, center.y - r - tol, center.z - r - tol),
            Point3::new(center.x + r + tol, center.y + r + tol, center.z + r + tol),
        );
        let center_inside = self.is_strictly_inside(center, tol);
        let mut min_dist = f64::INFINITY;
        let mut min_face = self.tris[0].face_id;

        for tri in &self.tris {
            if tri.has_exact_curved {
                continue;
            }
            if !tri.aabb.intersects(&sphere_aabb) && !center_inside {
                continue;
            }
            let cp = closest_point_on_triangle(center, tri.a, tri.b, tri.c);
            let d = center.distance(cp);
            if d < min_dist {
                min_dist = d;
                min_face = tri.face_id;
            }
        }

        for cf in &self.curved_faces {
            if !cf.expanded_aabb.intersects(&sphere_aabb) && !center_inside {
                continue;
            }
            if let Some(ext) = cf.oracle.closest(center)
                && ext.distance < min_dist
            {
                min_dist = ext.distance;
                min_face = cf.face_id;
            }
        }

        if center_inside {
            let pen = r + if min_dist.is_finite() { min_dist } else { 0.0 };
            worst = Some((min_face, pen));
        } else if min_dist < r {
            let pen = (r - min_dist).max(0.0);
            if worst.is_none_or(|(_, p)| pen > p) {
                worst = Some((min_face, pen));
            }
        }

        // 2. Cylindrical flute shank above ball equator (`center.z + tol` .. `cl.z + flute_len`).
        let shank_bottom = center.z + tol;
        let shank_top = cl.z + flute_len;
        if shank_top > shank_bottom
            && let Some(hit) =
                self.check_cylinder_envelope(cl.x, cl.y, r, shank_bottom, shank_top, tol)
            && worst.is_none_or(|(_, p)| hit.1 > p)
        {
            worst = Some(hit);
        }

        worst
    }

    fn check_flat_end_at(
        &self,
        cl: Point3,
        r: f64,
        flute_len: f64,
        tol: f64,
    ) -> Option<(FaceId, f64)> {
        let mut worst: Option<(FaceId, f64)> = None;

        // 1. Check points on the bottom cutting disk at `z = cl.z` for strict solid interior penetration.
        let mut disk_samples = [Point3::new(cl.x, cl.y, cl.z); 9];
        let rim_r = (r - tol * 0.5).max(0.0);
        for k in 0..8 {
            let ang = (k as f64) * std::f64::consts::FRAC_PI_4;
            disk_samples[k + 1] =
                Point3::new(cl.x + rim_r * ang.cos(), cl.y + rim_r * ang.sin(), cl.z);
        }
        for sample in disk_samples {
            if let Some((fid, d)) = self.interior_penetration(sample, tol)
                && worst.is_none_or(|(_, p)| d > p)
            {
                worst = Some((fid, d));
            }
        }

        // 2. Check the cylindrical cutter body (`z in [cl.z + tol, cl.z + flute_len]`) against walls.
        if let Some(hit) =
            self.check_cylinder_envelope(cl.x, cl.y, r, cl.z + tol, cl.z + flute_len, tol)
            && worst.is_none_or(|(_, p)| hit.1 > p)
        {
            worst = Some(hit);
        }

        worst
    }

    fn check_cylinder_envelope(
        &self,
        cx: f64,
        cy: f64,
        r: f64,
        z_lo: f64,
        z_hi: f64,
        tol: f64,
    ) -> Option<(FaceId, f64)> {
        self.check_cylinder_envelope_filtered(cx, cy, r, z_lo, z_hi, tol, &[])
    }

    #[allow(clippy::too_many_arguments)]
    fn check_cylinder_envelope_filtered(
        &self,
        cx: f64,
        cy: f64,
        r: f64,
        z_lo: f64,
        z_hi: f64,
        tol: f64,
        analytic_bores: &[&CylinderHoleInfo],
    ) -> Option<(FaceId, f64)> {
        let cyl_aabb = Aabb3::new(
            Point3::new(cx - r - tol, cy - r - tol, z_lo),
            Point3::new(cx + r + tol, cy + r + tol, z_hi),
        );
        let mut worst: Option<(FaceId, f64)> = None;

        for tri in &self.tris {
            if tri.has_exact_curved || !tri.aabb.intersects(&cyl_aabb) {
                continue;
            }
            if analytic_bores.iter().any(|h| h.face_id == tri.face_id) {
                continue;
            }
            let overlap_lo = tri.aabb.min.z.max(z_lo);
            let overlap_hi = tri.aabb.max.z.min(z_hi);
            if overlap_hi < overlap_lo {
                continue;
            }
            let z_probes = [overlap_lo, 0.5 * (overlap_lo + overlap_hi), overlap_hi];
            for zp in z_probes {
                let axis_pt = Point3::new(cx, cy, zp);
                let cp = closest_point_on_triangle(axis_pt, tri.a, tri.b, tri.c);
                if cp.z < z_lo || cp.z > z_hi {
                    continue;
                }
                let radial = (cp.x - cx).hypot(cp.y - cy);
                if radial < r - tol * 0.25 {
                    let is_bore_mouth_chord = analytic_bores.iter().any(|h| {
                        let near_cap =
                            (cp.z - h.z_min).abs() <= tol || (cp.z - h.z_max).abs() <= tol;
                        let r_from_bore = (cp.x - h.origin.x).hypot(cp.y - h.origin.y);
                        near_cap && r_from_bore >= h.radius - h.chord_sagitta - tol * 2.0
                    });
                    if is_bore_mouth_chord {
                        continue;
                    }
                    let radial_pen = r - radial;
                    let z_pen = (cp.z - (z_lo - tol)).max(0.0);
                    let pen = radial_pen.min(z_pen);
                    if worst.is_none_or(|(_, p)| pen > p) {
                        worst = Some((tri.face_id, pen));
                    }
                }
            }
        }

        // Exact curved-face side/shank envelope check so convex curved walls with chord sagitta > tol
        // cannot slip past a cylindrical shank or flat end mill.
        for cf in &self.curved_faces {
            if analytic_bores.iter().any(|h| h.face_id == cf.face_id) {
                continue;
            }
            if !cf.expanded_aabb.intersects(&cyl_aabb) {
                continue;
            }
            let overlap_lo = cf.expanded_aabb.min.z.max(z_lo);
            let overlap_hi = cf.expanded_aabb.max.z.min(z_hi);
            if overlap_hi < overlap_lo {
                continue;
            }
            let z_step = (r * 0.5).clamp(0.5, 4.0);
            let z_steps = ((overlap_hi - overlap_lo) / z_step).ceil().clamp(2.0, 16.0) as usize;
            for step in 0..=z_steps {
                let zp = overlap_lo + (overlap_hi - overlap_lo) * (step as f64 / z_steps as f64);
                let axis_pt = Point3::new(cx, cy, zp);
                let Some(ext) = cf.oracle.closest(axis_pt) else {
                    continue;
                };
                let cp = ext.point;
                if cp.z < z_lo || cp.z > z_hi {
                    continue;
                }
                let radial = (cp.x - cx).hypot(cp.y - cy);
                if radial < r - tol * 0.25 {
                    let radial_pen = r - radial;
                    let z_pen = (cp.z - (z_lo - tol)).max(0.0);
                    let pen = radial_pen.min(z_pen);
                    if worst.is_none_or(|(_, p)| pen > p) {
                        worst = Some((cf.face_id, pen));
                    }
                }
            }
        }

        worst
    }

    fn nearest_surface_detailed(&self, p: Point3, boundary_tol: f64) -> NearestSurfaceHit {
        let mut best_d = f64::INFINITY;
        let mut best_face = self.tris[0].face_id;
        let mut best_point = p;
        let mut best_curved_sliver_signed: Option<f64> = None;

        for tri in &self.tris {
            if tri.has_exact_curved {
                continue;
            }
            if box_point_distance(&tri.aabb, p) >= best_d {
                continue;
            }
            let cp = closest_point_on_triangle(p, tri.a, tri.b, tri.c);
            let d = p.distance(cp);
            if d < best_d {
                best_d = d;
                best_face = tri.face_id;
                best_point = cp;
                best_curved_sliver_signed = None;
            }
        }

        for cf in &self.curved_faces {
            if box_point_distance(&cf.expanded_aabb, p) >= best_d {
                continue;
            }
            let Some(ext) = cf.oracle.closest(p) else {
                continue;
            };
            let (d, cp, uv) = (ext.distance, ext.point, ext.uv);
            if d < best_d {
                best_d = d;
                best_face = cf.face_id;
                best_point = cp;
                best_curved_sliver_signed = if d > 1e-12
                    && d <= cf.sagitta_bound + boundary_tol
                    && let Some(uv_val) = uv
                    && cf.oracle.contains_uv(uv_val)
                {
                    let sample = cf.oracle.surface().eval(uv_val.0, uv_val.1);
                    let outward = match cf.sense {
                        Sense::Forward => sample.normal,
                        Sense::Reversed => sample.normal * -1.0,
                    };
                    let signed = (p - cp).dot(outward);
                    if (signed / d).abs() > 0.95 {
                        Some(signed)
                    } else {
                        None
                    }
                } else {
                    None
                };
            }
        }

        NearestSurfaceHit {
            distance: best_d,
            face_id: best_face,
            point: best_point,
            curved_sliver_signed: best_curved_sliver_signed,
        }
    }

    fn interior_penetration(&self, p: Point3, boundary_tol: f64) -> Option<(FaceId, f64)> {
        if !self.body_bounds.contains_point(p) {
            return None;
        }
        let nearest = self.nearest_surface_detailed(p, boundary_tol);
        if nearest.distance <= boundary_tol {
            return None;
        }
        if let Some(signed) = nearest.curved_sliver_signed {
            return (signed < -boundary_tol).then_some((nearest.face_id, -signed));
        }
        let _ = nearest.point;
        self.winding_inside(p)
            .then_some((nearest.face_id, nearest.distance))
    }

    /// Strict solid interior test combining exact curved-surface sagitta classification with the
    /// generalized 3D solid-angle winding number.
    fn is_strictly_inside(&self, p: Point3, boundary_tol: f64) -> bool {
        self.interior_penetration(p, boundary_tol).is_some()
    }

    fn winding_inside(&self, p: Point3) -> bool {
        let mut total_omega = 0.0_f64;
        for tri in &self.tris {
            let u = tri.a - p;
            let v = tri.b - p;
            let w = tri.c - p;
            let lu = u.length();
            let lv = v.length();
            let lw = w.length();
            if lu <= 1e-12 || lv <= 1e-12 || lw <= 1e-12 {
                return false;
            }
            let num = u.dot(v.cross(w));
            let den = lu * lv * lw + u.dot(v) * lw + v.dot(w) * lu + w.dot(u) * lv;
            total_omega += 2.0 * num.atan2(den);
        }
        (total_omega / (4.0 * std::f64::consts::PI)) > 0.5
    }
}

/// Conservative upper bound on the tessellation chord/surface sagitta of a curved face given
/// raw tessellation triangles.
pub(crate) fn estimate_curved_sagitta_from_triangles(
    surface: &SurfaceDef,
    face_tris: &[crate::tessellate::Triangle],
    linear_tol: f64,
) -> f64 {
    estimate_curved_sagitta_iter(
        surface,
        face_tris.len(),
        face_tris.iter().map(|t| (t.a, t.b, t.c)),
        linear_tol,
    )
}

/// Conservative upper bound on the tessellation chord/surface sagitta of a curved face.
fn estimate_curved_sagitta(
    surface: &SurfaceDef,
    tris: &[SolidTri],
    indices: &[usize],
    linear_tol: f64,
) -> f64 {
    estimate_curved_sagitta_iter(
        surface,
        indices.len(),
        indices.iter().map(|&idx| {
            let t = tris[idx];
            (t.a, t.b, t.c)
        }),
        linear_tol,
    )
}

fn estimate_curved_sagitta_iter(
    surface: &SurfaceDef,
    count: usize,
    tri_iter: impl Iterator<Item = (Point3, Point3, Point3)>,
    linear_tol: f64,
) -> f64 {
    let is_analytic = matches!(
        surface,
        SurfaceDef::Cylinder { .. }
            | SurfaceDef::Sphere { .. }
            | SurfaceDef::Cone { .. }
            | SurfaceDef::Torus { .. }
    );
    let stride = if is_analytic || count <= 256 {
        1
    } else {
        (count / 256).max(1)
    };

    let mut max_measured = 0.0_f64;
    let mut max_edge_len = 0.0_f64;
    for (k, (a, b, c)) in tri_iter.enumerate() {
        let e0 = a.distance(b);
        let e1 = b.distance(c);
        let e2 = c.distance(a);
        let tri_max_edge = e0.max(e1).max(e2);
        if tri_max_edge > max_edge_len {
            max_edge_len = tri_max_edge;
        }
        if k % stride != 0 {
            continue;
        }
        let probes = [
            Point3::new(0.5 * (a.x + b.x), 0.5 * (a.y + b.y), 0.5 * (a.z + b.z)),
            Point3::new(0.5 * (b.x + c.x), 0.5 * (b.y + c.y), 0.5 * (b.z + c.z)),
            Point3::new(0.5 * (c.x + a.x), 0.5 * (c.y + a.y), 0.5 * (c.z + a.z)),
            Point3::new(
                (a.x + b.x + c.x) / 3.0,
                (a.y + b.y + c.y) / 3.0,
                (a.z + b.z + c.z) / 3.0,
            ),
        ];
        for pt in probes {
            if let Some(proj) = surface.closest_point(pt, None, 1e-7)
                && proj.distance.is_finite()
                && proj.distance > max_measured
            {
                max_measured = proj.distance;
            }
        }
    }

    let analytic_sagitta = match surface {
        SurfaceDef::Cylinder { radius, .. } => {
            let r = radius.abs();
            let half = (0.5 * max_edge_len).min(r);
            r - (r * r - half * half).max(0.0).sqrt()
        }
        SurfaceDef::Sphere { radius, .. } => {
            let r = radius.abs();
            let half = (0.6 * max_edge_len).min(r);
            r - (r * r - half * half).max(0.0).sqrt()
        }
        SurfaceDef::Torus { minor_radius, .. } => {
            let r = minor_radius.abs();
            let half = (0.5 * max_edge_len).min(r);
            r - (r * r - half * half).max(0.0).sqrt()
        }
        _ => 0.0,
    };

    let base = max_measured.max(analytic_sagitta);
    (base * 2.5 + linear_tol * 8.0).max(linear_tol * 8.0)
}

#[inline]
fn box_point_distance(bounds: &Aabb3, p: Point3) -> f64 {
    let dx = (bounds.min.x - p.x).max(p.x - bounds.max.x).max(0.0);
    let dy = (bounds.min.y - p.y).max(p.y - bounds.max.y).max(0.0);
    let dz = (bounds.min.z - p.z).max(p.z - bounds.max.z).max(0.0);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Exact closest point on triangle `(a, b, c)` to query point `p` (Ericson, Real-Time Collision Detection).
fn closest_point_on_triangle(p: Point3, a: Point3, b: Point3, c: Point3) -> Point3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }

    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }

    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}
