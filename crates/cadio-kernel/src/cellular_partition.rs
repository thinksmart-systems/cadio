//! Hybrid multi-body cellular decomposition across solids, sheets, and wires.
//!
//! Splits solids by sheets, decomposes overlapping multi-solid sets into non-overlapping
//! volume cells with provenance (`CellOrigin`), splits and classifies wire segments against
//! solid boundaries, tracks entity lineage in [`CellTracker`], and selectively reassembles
//! subsets via [`select_cells`].

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, NurbsCurve,
    NurbsCurve2, PCurve, Point3, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, TopologyJournal,
    Vector3, Vertex,
};

use crate::capability::{BooleanOperation, Capability};
use crate::cell_tracker::CellTracker;
use crate::classify::{PointLocation, classify_point};
use crate::error::KernelError;
use crate::face_split::{SplitCurve, split_face};
use crate::fuse::{FuseOptions, general_fuse_with_options, split_solid_by_sheet};
use crate::mass;
use crate::pcurve;
use crate::spatial::Aabb3;
use crate::surface_eval::SurfaceEval;
use crate::validate::validate;

/// Provenance naming which input body index or indices contributed to a partitioned cell.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CellOrigin {
    pub body_indices: BTreeSet<usize>,
}

impl CellOrigin {
    pub fn single(index: usize) -> Self {
        let mut body_indices = BTreeSet::new();
        body_indices.insert(index);
        Self { body_indices }
    }

    pub fn merged(&self, other: &Self) -> Self {
        let mut body_indices = self.body_indices.clone();
        body_indices.extend(&other.body_indices);
        Self { body_indices }
    }
}

/// One closed three-dimensional volume cell produced by cellular decomposition.
#[derive(Debug, Clone, PartialEq)]
pub struct CellVolume {
    pub id: EntityId,
    pub body: Body,
    pub origin: CellOrigin,
    pub volume: f64,
}

/// One two-dimensional trimmed sheet cell retained or produced by partitioning.
#[derive(Debug, Clone, PartialEq)]
pub struct CellSheet {
    pub id: EntityId,
    pub body: Body,
    pub origin: CellOrigin,
}

/// One one-dimensional wire segment cell classified against any solid volumes.
#[derive(Debug, Clone, PartialEq)]
pub struct CellWire {
    pub id: EntityId,
    pub body: Body,
    pub origin: CellOrigin,
    pub inside_solids: BTreeSet<usize>,
    pub on_boundary_solids: BTreeSet<usize>,
}

/// Complete cellular complex produced by [`partition_mixed_bodies`].
#[derive(Debug, Clone)]
pub struct CellularPartitionResult {
    pub volumes: Vec<CellVolume>,
    pub sheets: Vec<CellSheet>,
    pub wires: Vec<CellWire>,
    pub tracker: CellTracker,
    pub journal: TopologyJournal,
}

/// Filtering rules evaluated by [`select_cells`] to extract or combine a subset of cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectiveKeepRule {
    KeepOrigins(BTreeSet<usize>),
    ExcludeOrigins(BTreeSet<usize>),
    KeepOnlyVolumes,
    KeepAllVolumes,
    KeepSheets,
    KeepWires,
    /// Assemble selected volume and sheet cells into a single [`BodyKind::NonManifold`] complex
    /// that shares internal partition faces and seam edges between adjacent cells.
    AssembleNonManifold,
}

fn refuse(reason: String) -> KernelError {
    KernelError::unsupported(Capability::Boolean(BooleanOperation::Union), reason)
}

fn valid_tolerance(tolerance: Tolerance) -> Result<(), KernelError> {
    if tolerance.linear.is_finite()
        && tolerance.linear > 0.0
        && tolerance.angular.is_finite()
        && tolerance.angular > 0.0
    {
        Ok(())
    } else {
        Err(refuse(
            "the tolerance is not a positive finite distance".to_owned(),
        ))
    }
}

fn body_aabb(body: &Body) -> Option<Aabb3> {
    let mut iter = body.vertices.iter().map(|v| v.point);
    let first = iter.next()?;
    let (mut min_p, mut max_p) = (first, first);
    for p in iter {
        min_p = Point3::new(min_p.x.min(p.x), min_p.y.min(p.y), min_p.z.min(p.z));
        max_p = Point3::new(max_p.x.max(p.x), max_p.y.max(p.y), max_p.z.max(p.z));
    }
    Some(Aabb3::new(min_p, max_p))
}

fn aabb_overlaps(a: &Body, b: &Body, pad: f64) -> bool {
    match (body_aabb(a), body_aabb(b)) {
        (Some(ba), Some(bb)) => ba.expanded(pad).intersects(&bb.expanded(pad)),
        _ => false,
    }
}

struct CellRemapper<'a> {
    source: &'a Body,
    builder: Builder,
    surf_map: BTreeMap<usize, SurfaceRef>,
    surfaces: Vec<SurfaceDef>,
    curve_map: BTreeMap<usize, CurveRef>,
    curves: Vec<CurveDef>,
    vert_map: BTreeMap<u64, EntityId>,
    vertices: Vec<Vertex>,
    edge_map: BTreeMap<u64, EntityId>,
    edges: Vec<Edge>,
}

impl<'a> CellRemapper<'a> {
    fn new(source: &'a Body) -> Self {
        Self {
            source,
            builder: Builder::new(),
            surf_map: BTreeMap::new(),
            surfaces: Vec::new(),
            curve_map: BTreeMap::new(),
            curves: Vec::new(),
            vert_map: BTreeMap::new(),
            vertices: Vec::new(),
            edge_map: BTreeMap::new(),
            edges: Vec::new(),
        }
    }

    fn vertex(&mut self, vid: EntityId) -> Result<EntityId, KernelError> {
        if let Some(&mapped) = self.vert_map.get(&vid.value()) {
            return Ok(mapped);
        }
        let v = self.source.vertex(vid).ok_or(KernelError::Degenerate {
            what: "dangling vertex in extracted cell",
        })?;
        let nid = self.builder.id();
        self.vert_map.insert(vid.value(), nid);
        self.vertices.push(Vertex {
            id: nid,
            point: v.point,
            tolerance: v.tolerance,
        });
        Ok(nid)
    }

    fn edge(&mut self, eid: EntityId) -> Result<EntityId, KernelError> {
        if let Some(&mapped) = self.edge_map.get(&eid.value()) {
            return Ok(mapped);
        }
        let e = self.source.edge(eid).ok_or(KernelError::Degenerate {
            what: "dangling edge in extracted cell",
        })?;
        let c = self.source.curve(e.curve).ok_or(KernelError::Degenerate {
            what: "dangling curve in extracted cell",
        })?;
        let cref = if let Some(&cr) = self.curve_map.get(&e.curve.0) {
            cr
        } else {
            let cr = CurveRef(self.curves.len());
            self.curves.push(c.clone());
            self.curve_map.insert(e.curve.0, cr);
            cr
        };
        let v0 = self.vertex(e.vertices[0])?;
        let v1 = self.vertex(e.vertices[1])?;
        let nid = self.builder.id();
        self.edge_map.insert(eid.value(), nid);
        self.edges.push(Edge {
            id: nid,
            curve: cref,
            vertices: [v0, v1],
            tolerance: e.tolerance,
        });
        Ok(nid)
    }

    fn surface(&mut self, sref: SurfaceRef) -> Result<SurfaceRef, KernelError> {
        if let Some(&mapped) = self.surf_map.get(&sref.0) {
            return Ok(mapped);
        }
        let s = self.source.surface(sref).ok_or(KernelError::Degenerate {
            what: "dangling surface in extracted cell",
        })?;
        let sr = SurfaceRef(self.surfaces.len());
        self.surfaces.push(s.clone());
        self.surf_map.insert(sref.0, sr);
        Ok(sr)
    }
}

/// Extract a single [`Shell`] from `source` as a standalone [`Body`] of `kind`.
fn extract_shell_body(
    source: &Body,
    shell: &Shell,
    kind: BodyKind,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    if shell.faces.is_empty() {
        return Err(KernelError::Degenerate {
            what: "cannot build cell from empty shell",
        });
    }
    let mut remapper = CellRemapper::new(source);
    let mut faces = Vec::with_capacity(shell.faces.len());
    for face in &shell.faces {
        let sref = remapper.surface(face.surface)?;
        let mut loops = Vec::with_capacity(face.loops.len());
        for lp in &face.loops {
            let mut coedges = Vec::with_capacity(lp.coedges.len());
            for ce in &lp.coedges {
                let eid = remapper.edge(ce.edge)?;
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
            id: remapper.builder.id(),
            surface: sref,
            sense: face.sense,
            loops,
            domain: face.domain,
            tolerance: face.tolerance,
        });
    }

    let mut out = Body {
        id: remapper.builder.id(),
        kind,
        sweep: None,
        shells: vec![Shell { faces }],
        surfaces: remapper.surfaces,
        curves: remapper.curves,
        edges: remapper.edges,
        vertices: remapper.vertices,
        tolerance,
    };
    pcurve::fill_pcurves(&mut out);
    validate(&out).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;
    Ok(out)
}

fn split_body_shells(body: &Body, tolerance: Tolerance) -> Result<Vec<(Body, f64)>, KernelError> {
    let mut out = Vec::new();
    let min_vol = tolerance.linear.powi(3) * 1e-3;
    for shell in &body.shells {
        if shell.faces.is_empty() {
            continue;
        }
        let sub = extract_shell_body(body, shell, BodyKind::Solid, tolerance)?;
        let vol = mass::try_volume(&sub)?.abs();
        if vol > min_vol {
            out.push((sub, vol));
        }
    }
    Ok(out)
}

fn compose_journal(dst: &mut TopologyJournal, src: &TopologyJournal) {
    for ch in src.changes() {
        match ch {
            cadio_model::TopologyChange::Created { id } => dst.created(*id),
            cadio_model::TopologyChange::Split { from, into } => {
                dst.split(*from, into.clone());
            }
            cadio_model::TopologyChange::Merged { from, into } => {
                dst.merged(from.clone(), *into);
            }
            cadio_model::TopologyChange::Deleted { id } => dst.deleted(*id),
        }
    }
}

fn surface_matches_sheet(body: &Body, face: &Face, sheet: &Body, tol: f64) -> bool {
    let Some(s_face) = body.surface(face.surface) else {
        return false;
    };
    let mut sample_pts = Vec::new();
    for lp in &face.loops {
        for ce in &lp.coedges {
            if let Some(e) = body.edge(ce.edge)
                && let Some(c) = body.curve(e.curve)
            {
                sample_pts.push(c.point_at(0.5));
            }
        }
    }
    if sample_pts.is_empty() {
        return false;
    }
    let avg = sample_pts
        .iter()
        .fold(Vector3::ZERO, |acc, p| acc + Vector3::from(*p))
        * (1.0 / sample_pts.len() as f64);
    let centroid = Point3::new(avg.x, avg.y, avg.z);
    for sh in &sheet.shells {
        for sf in &sh.faces {
            let Some(ss) = sheet.surface(sf.surface) else {
                continue;
            };
            match (s_face, ss) {
                (SurfaceDef::Plane { normal: n0, .. }, SurfaceDef::Plane { normal: n1, .. }) => {
                    if let (Some(u0), Some(u1)) = (n0.normalized(), n1.normalized())
                        && u0.cross(u1).length() <= 1e-4
                        && let Some(cp) = ss.closest_point(centroid, sf.domain, tol)
                        && cp.point.distance(centroid) <= tol * 32.0
                    {
                        return true;
                    }
                }
                _ => {
                    if let Some(cp) = ss.closest_point(centroid, sf.domain, tol)
                        && cp.point.distance(centroid) <= tol * 32.0
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Extract dividing sheet faces created when `sheet` split `solid`.
fn extract_dividing_sheet(
    front_shell_body: &Body,
    sheet: &Body,
    tolerance: Tolerance,
) -> Option<Body> {
    let cap_faces: Vec<&Face> = front_shell_body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| surface_matches_sheet(front_shell_body, f, sheet, tolerance.linear))
        .collect();
    if cap_faces.is_empty() {
        return None;
    }
    let cap_shell = Shell {
        faces: cap_faces.into_iter().cloned().collect(),
    };
    extract_shell_body(front_shell_body, &cap_shell, BodyKind::Sheet, tolerance).ok()
}

fn sub_curve_interval(curve: &CurveDef, t0: f64, t1: f64) -> Result<CurveDef, KernelError> {
    let span_t = (t1 - t0).abs();
    if span_t <= 1e-12 {
        return Err(KernelError::Degenerate {
            what: "wire segment collapsed to zero parameter length",
        });
    }
    match curve {
        CurveDef::Line { .. } => {
            let p0 = curve.point_at(t0);
            let p1 = curve.point_at(t1);
            if p0.distance(p1) <= 1e-12 {
                return Err(KernelError::Degenerate {
                    what: "degenerate split wire line segment",
                });
            }
            Ok(CurveDef::line(p0, p1))
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => Ok(CurveDef::Circle {
            centre: *centre,
            normal: *normal,
            radius: *radius,
            start: start + span * t0,
            span: span * (t1 - t0),
        }),
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => Ok(CurveDef::Ellipse {
            centre: *centre,
            normal: *normal,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span * t0,
            span: span * (t1 - t0),
        }),
        _ => {
            let n_pts = 16usize;
            let mut ctrl = Vec::with_capacity(n_pts + 1);
            for i in 0..=n_pts {
                let u = i as f64 / n_pts as f64;
                ctrl.push(curve.point_at(t0 + (t1 - t0) * u));
            }
            let n = ctrl.len();
            let mut knots = vec![0.0, 0.0];
            for i in 1..n {
                if i + 1 < n {
                    knots.push(i as f64 / (n - 1) as f64);
                }
            }
            knots.push(1.0);
            knots.push(1.0);
            let nurbs = NurbsCurve::new(1, ctrl, vec![1.0; n], knots).map_err(|_| {
                KernelError::Degenerate {
                    what: "failed to construct polyline sub-wire curve",
                }
            })?;
            Ok(CurveDef::Nurbs(nurbs))
        }
    }
}

fn loc_rank(loc: &PointLocation) -> u8 {
    match loc {
        PointLocation::Inside => 0,
        PointLocation::OnBoundary { .. } => 1,
        PointLocation::Outside => 2,
    }
}

fn find_wire_solid_transitions(curve: &CurveDef, solid: &Body, tolerance: Tolerance) -> Vec<f64> {
    let mut splits = Vec::new();
    let samples = 128usize;
    let mut prev_t = 0.0;
    let Ok(mut prev_loc) = classify_point(solid, curve.point_at(0.0), tolerance) else {
        return splits;
    };
    for i in 1..=samples {
        let cur_t = i as f64 / samples as f64;
        let Ok(cur_loc) = classify_point(solid, curve.point_at(cur_t), tolerance) else {
            continue;
        };
        if loc_rank(&prev_loc) != loc_rank(&cur_loc) {
            let mut lo = prev_t;
            let mut hi = cur_t;
            let r_lo = loc_rank(&prev_loc);
            for _ in 0..28 {
                let mid = 0.5 * (lo + hi);
                if let Ok(ml) = classify_point(solid, curve.point_at(mid), tolerance) {
                    if loc_rank(&ml) == r_lo {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                } else {
                    break;
                }
            }
            splits.push(0.5 * (lo + hi));
        }
        prev_t = cur_t;
        prev_loc = cur_loc;
    }
    splits
}

fn try_imprint_wire_segment_on_solid(
    solid: &Body,
    face_id: EntityId,
    curve: &CurveDef,
    tolerance: Tolerance,
) -> Option<Body> {
    let face = solid
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| f.id == face_id)?;
    let surface = solid.surface(face.surface)?;
    if !matches!(surface, SurfaceDef::Plane { .. }) {
        return None;
    }
    let pcurve = pcurve::curve_on(surface, curve)?;
    let split_curve = SplitCurve::new(curve.clone(), pcurve, false);
    let split_res = split_face(solid, face_id, &[split_curve], tolerance).ok()?;
    if split_res.face_ids.len() < 2 {
        return None;
    }
    let _ = solid.faces_max_id().max(split_res.sheet.faces_max_id());
    None
}

trait MaxEntityId {
    fn faces_max_id(&self) -> u64;
}

impl MaxEntityId for Body {
    fn faces_max_id(&self) -> u64 {
        let fmax = self
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .map(|f| f.id.value())
            .max()
            .unwrap_or(0);
        let vmax = self
            .vertices
            .iter()
            .map(|v| v.id.value())
            .max()
            .unwrap_or(0);
        let emax = self.edges.iter().map(|e| e.id.value()).max().unwrap_or(0);
        fmax.max(vmax).max(emax).max(self.id.value())
    }
}

fn make_wire_body(curve: CurveDef, tolerance: Tolerance) -> Result<Body, KernelError> {
    let p0 = curve.point_at(0.0);
    let p1 = curve.point_at(1.0);
    let mut builder = Builder::new();
    let v0 = builder.id();
    let closed = p0.distance(p1) <= tolerance.linear;
    let v1 = if closed { v0 } else { builder.id() };
    let eid = builder.id();
    let bid = builder.id();
    let mut vertices = vec![Vertex {
        id: v0,
        point: p0,
        tolerance,
    }];
    if !closed {
        vertices.push(Vertex {
            id: v1,
            point: p1,
            tolerance,
        });
    }
    let body = Body {
        id: bid,
        kind: BodyKind::Wire,
        sweep: None,
        shells: Vec::new(),
        surfaces: Vec::new(),
        curves: vec![curve],
        edges: vec![Edge {
            id: eid,
            curve: CurveRef(0),
            vertices: [v0, v1],
            tolerance,
        }],
        vertices,
        tolerance,
    };
    validate(&body).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;
    Ok(body)
}

/// Decompose a heterogeneous collection of solid, sheet, and wire bodies into disjoint
/// dimensional cells with origin provenance and [`CellTracker`] lineage.
pub fn partition_mixed_bodies(
    bodies: &[&Body],
    options: FuseOptions,
    tolerance: Tolerance,
) -> Result<CellularPartitionResult, KernelError> {
    if bodies.is_empty() {
        return Err(refuse(
            "cellular partition requires at least one body".to_owned(),
        ));
    }
    valid_tolerance(tolerance)?;

    let mut solid_inputs: Vec<(usize, &Body)> = Vec::new();
    let mut sheet_inputs: Vec<(usize, &Body)> = Vec::new();
    let mut wire_inputs: Vec<(usize, &Body)> = Vec::new();
    for (idx, body) in bodies.iter().enumerate() {
        validate(body).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;
        match body.kind {
            BodyKind::Solid => solid_inputs.push((idx, *body)),
            BodyKind::Sheet => sheet_inputs.push((idx, *body)),
            BodyKind::Wire => wire_inputs.push((idx, *body)),
            BodyKind::NonManifold => {
                return Err(refuse(
                    "cellular partition does not accept a non-manifold body as input".to_owned(),
                ));
            }
        }
    }

    let mut tracker = CellTracker::new();
    let mut journal = TopologyJournal::default();

    // 1. Multi-solid cellular overlay: decompose overlapping solids into disjoint regions.
    let mut active_solids: Vec<(Body, CellOrigin)> = Vec::new();
    for (idx_k, solid_k) in &solid_inputs {
        let mut remainder: Vec<Body> = vec![(*solid_k).clone()];
        let mut next_solids: Vec<(Body, CellOrigin)> = Vec::with_capacity(active_solids.len() + 2);

        for (cell_body, cell_origin) in active_solids {
            if !aabb_overlaps(&cell_body, solid_k, tolerance.linear * 4.0) {
                next_solids.push((cell_body, cell_origin));
                continue;
            }
            let inter_res = general_fuse_with_options(
                &cell_body,
                solid_k,
                BooleanOperation::Intersection,
                options,
                tolerance,
            );
            let mut intersected = false;
            if let Ok(inter) = inter_res
                && let Ok(parts) = split_body_shells(&inter.body, tolerance)
                && !parts.is_empty()
            {
                intersected = true;
                tracker.push_journal_with_bodies(&inter.journal, &cell_body, &inter.body);
                compose_journal(&mut journal, &inter.journal);
                let merged_origin = cell_origin.merged(&CellOrigin::single(*idx_k));
                for (part_body, _) in parts {
                    next_solids.push((part_body, merged_origin.clone()));
                }

                if let Ok(diff_a) = general_fuse_with_options(
                    &cell_body,
                    solid_k,
                    BooleanOperation::Removal,
                    options,
                    tolerance,
                ) && let Ok(rem_a_parts) = split_body_shells(&diff_a.body, tolerance)
                {
                    tracker.push_journal_with_bodies(&diff_a.journal, &cell_body, &diff_a.body);
                    compose_journal(&mut journal, &diff_a.journal);
                    for (part_body, _) in rem_a_parts {
                        next_solids.push((part_body, cell_origin.clone()));
                    }
                }

                let mut new_remainder = Vec::new();
                for rem_piece in remainder {
                    if !aabb_overlaps(&rem_piece, &cell_body, tolerance.linear * 4.0) {
                        new_remainder.push(rem_piece);
                        continue;
                    }
                    match general_fuse_with_options(
                        &rem_piece,
                        &cell_body,
                        BooleanOperation::Removal,
                        options,
                        tolerance,
                    ) {
                        Ok(diff_b) => {
                            if let Ok(rem_b_parts) = split_body_shells(&diff_b.body, tolerance) {
                                tracker.push_journal_with_bodies(
                                    &diff_b.journal,
                                    &rem_piece,
                                    &diff_b.body,
                                );
                                compose_journal(&mut journal, &diff_b.journal);
                                for (part_body, _) in rem_b_parts {
                                    new_remainder.push(part_body);
                                }
                            }
                        }
                        Err(_) => {
                            // `rem_piece` was completely contained inside `cell_body`.
                        }
                    }
                }
                remainder = new_remainder;
            }
            if !intersected {
                next_solids.push((cell_body, cell_origin));
            }
        }
        for rem_piece in remainder {
            for (part_body, _) in split_body_shells(&rem_piece, tolerance)? {
                next_solids.push((part_body, CellOrigin::single(*idx_k)));
            }
        }
        active_solids = next_solids;
    }

    // 2. Partition solid volume cells against all sheet tools and record dividing sheets.
    let mut sheet_cells: Vec<CellSheet> = Vec::new();
    let mut id_gen = Builder::new();
    for &(sheet_idx, sheet_body) in &sheet_inputs {
        let mut split_next: Vec<(Body, CellOrigin)> = Vec::new();
        let mut sheet_produced_cut = false;
        for (cell_body, cell_origin) in active_solids {
            if !aabb_overlaps(&cell_body, sheet_body, tolerance.linear * 4.0) {
                split_next.push((cell_body, cell_origin));
                continue;
            }
            match split_solid_by_sheet(&cell_body, sheet_body, true, true, tolerance) {
                Ok(split_res) => {
                    let parts = split_body_shells(&split_res.body, tolerance)?;
                    if parts.len() >= 2 {
                        sheet_produced_cut = true;
                        tracker.push_journal_with_bodies(
                            &split_res.journal,
                            &cell_body,
                            &split_res.body,
                        );
                        compose_journal(&mut journal, &split_res.journal);
                        if let Some(div_sheet) =
                            extract_dividing_sheet(&parts[0].0, sheet_body, tolerance)
                        {
                            let sid = id_gen.id();
                            journal.created(sid);
                            sheet_cells.push(CellSheet {
                                id: sid,
                                body: div_sheet,
                                origin: CellOrigin::single(sheet_idx),
                            });
                        }
                        for (part_body, _) in parts {
                            split_next.push((part_body, cell_origin.clone()));
                        }
                    } else {
                        split_next.push((cell_body, cell_origin));
                    }
                }
                Err(_) => {
                    split_next.push((cell_body, cell_origin));
                }
            }
        }
        if !sheet_produced_cut {
            let sid = id_gen.id();
            journal.created(sid);
            sheet_cells.push(CellSheet {
                id: sid,
                body: sheet_body.clone(),
                origin: CellOrigin::single(sheet_idx),
            });
        }
        active_solids = split_next;
    }

    let volumes: Vec<CellVolume> = active_solids
        .into_iter()
        .map(|(body, origin)| {
            let volume = mass::try_volume(&body)?.abs();
            let cid = id_gen.id();
            journal.created(cid);
            Ok(CellVolume {
                id: cid,
                body,
                origin,
                volume,
            })
        })
        .collect::<Result<_, KernelError>>()?;

    // 3. Split and classify wires against partitioned solid volumes.
    let mut wire_cells: Vec<CellWire> = Vec::new();
    for &(wire_idx, wire_body) in &wire_inputs {
        for edge in &wire_body.edges {
            let Some(curve) = wire_body.curve(edge.curve) else {
                continue;
            };
            let mut cuts = vec![0.0_f64, 1.0_f64];
            for vol in &volumes {
                cuts.extend(find_wire_solid_transitions(curve, &vol.body, tolerance));
            }
            cuts.sort_by(f64::total_cmp);
            let mut dedup: Vec<f64> = Vec::with_capacity(cuts.len());
            for t in cuts {
                if dedup.last().is_none_or(|&prev| (t - prev) > 1e-6) {
                    dedup.push(t);
                }
            }
            if dedup.len() < 2 {
                continue;
            }
            for w in dedup.windows(2) {
                let Ok(sub_cv) = sub_curve_interval(curve, w[0], w[1]) else {
                    continue;
                };
                let mid = sub_cv.point_at(0.5);
                let mut inside_solids = BTreeSet::new();
                let mut on_boundary_solids = BTreeSet::new();
                for vol in &volumes {
                    if let Ok(loc) = classify_point(&vol.body, mid, tolerance) {
                        match loc {
                            PointLocation::Inside => {
                                inside_solids.extend(&vol.origin.body_indices);
                            }
                            PointLocation::OnBoundary { face, .. } => {
                                on_boundary_solids.extend(&vol.origin.body_indices);
                                let _ = try_imprint_wire_segment_on_solid(
                                    &vol.body, face, &sub_cv, tolerance,
                                );
                            }
                            PointLocation::Outside => {}
                        }
                    }
                }
                let seg_body = make_wire_body(sub_cv, tolerance)?;
                let wid = id_gen.id();
                journal.split(edge.id, vec![wid]);
                wire_cells.push(CellWire {
                    id: wid,
                    body: seg_body,
                    origin: CellOrigin::single(wire_idx),
                    inside_solids,
                    on_boundary_solids,
                });
            }
        }
    }

    Ok(CellularPartitionResult {
        volumes,
        sheets: sheet_cells,
        wires: wire_cells,
        tracker,
        journal,
    })
}

fn origin_matches_rules(origin: &CellOrigin, rules: &[SelectiveKeepRule]) -> bool {
    let mut keep_origin_filters: Vec<&BTreeSet<usize>> = Vec::new();
    for rule in rules {
        match rule {
            SelectiveKeepRule::ExcludeOrigins(set) => {
                if !origin.body_indices.is_disjoint(set) {
                    return false;
                }
            }
            SelectiveKeepRule::KeepOrigins(set) => keep_origin_filters.push(set),
            _ => {}
        }
    }
    if keep_origin_filters.is_empty() {
        return true;
    }
    keep_origin_filters
        .into_iter()
        .any(|set| set.iter().all(|idx| origin.body_indices.contains(idx)))
}

fn assemble_sheet_bodies(sheets: &[&Body], tolerance: Tolerance) -> Result<Body, KernelError> {
    let mut builder = Builder::new();
    let mut surfaces = Vec::new();
    let mut curves = Vec::new();
    let mut vertices = Vec::new();
    let mut edges = Vec::new();
    let mut faces = Vec::new();

    for sheet in sheets {
        let surf_offset = surfaces.len();
        surfaces.extend(sheet.surfaces.iter().cloned());
        let curve_offset = curves.len();
        curves.extend(sheet.curves.iter().cloned());
        let mut vmap = BTreeMap::new();
        for v in &sheet.vertices {
            let nv = builder.id();
            vmap.insert(v.id.value(), nv);
            vertices.push(Vertex {
                id: nv,
                point: v.point,
                tolerance: v.tolerance,
            });
        }
        let mut emap = BTreeMap::new();
        for e in &sheet.edges {
            let ne = builder.id();
            emap.insert(e.id.value(), ne);
            edges.push(Edge {
                id: ne,
                curve: CurveRef(e.curve.0 + curve_offset),
                vertices: [vmap[&e.vertices[0].value()], vmap[&e.vertices[1].value()]],
                tolerance: e.tolerance,
            });
        }
        for sh in &sheet.shells {
            for f in &sh.faces {
                let loops = f
                    .loops
                    .iter()
                    .map(|l| Loop {
                        coedges: l
                            .coedges
                            .iter()
                            .map(|c| Coedge {
                                edge: emap[&c.edge.value()],
                                sense: c.sense,
                                pcurve: c.pcurve.clone(),
                            })
                            .collect(),
                        internal: l.internal,
                        split: l.split,
                    })
                    .collect();
                faces.push(Face {
                    id: builder.id(),
                    surface: SurfaceRef(f.surface.0 + surf_offset),
                    sense: f.sense,
                    loops,
                    domain: f.domain,
                    tolerance: f.tolerance,
                });
            }
        }
    }

    let body = Body {
        id: builder.id(),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell { faces }],
        surfaces,
        curves,
        edges,
        vertices,
        tolerance,
    };
    validate(&body).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;
    Ok(body)
}

fn assemble_wire_bodies(wires: &[&Body], tolerance: Tolerance) -> Result<Body, KernelError> {
    let mut builder = Builder::new();
    let mut curves = Vec::new();
    let mut vertices = Vec::new();
    let mut edges = Vec::new();

    for wire in wires {
        let curve_offset = curves.len();
        curves.extend(wire.curves.iter().cloned());
        let mut vmap = BTreeMap::new();
        for v in &wire.vertices {
            let nv = builder.id();
            vmap.insert(v.id.value(), nv);
            vertices.push(Vertex {
                id: nv,
                point: v.point,
                tolerance: v.tolerance,
            });
        }
        for e in &wire.edges {
            edges.push(Edge {
                id: builder.id(),
                curve: CurveRef(e.curve.0 + curve_offset),
                vertices: [vmap[&e.vertices[0].value()], vmap[&e.vertices[1].value()]],
                tolerance: e.tolerance,
            });
        }
    }

    let body = Body {
        id: builder.id(),
        kind: BodyKind::Wire,
        sweep: None,
        shells: Vec::new(),
        surfaces: Vec::new(),
        curves,
        edges,
        vertices,
        tolerance,
    };
    validate(&body).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;
    Ok(body)
}

fn combine_multi_shell_solid(bodies: &[&Body], tolerance: Tolerance) -> Result<Body, KernelError> {
    let mut builder = Builder::new();
    let mut surfaces = Vec::new();
    let mut curves = Vec::new();
    let mut vertices = Vec::new();
    let mut edges = Vec::new();
    let mut shells = Vec::new();

    for solid in bodies {
        let surf_offset = surfaces.len();
        surfaces.extend(solid.surfaces.iter().cloned());
        let curve_offset = curves.len();
        curves.extend(solid.curves.iter().cloned());
        let mut vmap = BTreeMap::new();
        for v in &solid.vertices {
            let nv = builder.id();
            vmap.insert(v.id.value(), nv);
            vertices.push(Vertex {
                id: nv,
                point: v.point,
                tolerance: v.tolerance,
            });
        }
        let mut emap = BTreeMap::new();
        for e in &solid.edges {
            let ne = builder.id();
            emap.insert(e.id.value(), ne);
            edges.push(Edge {
                id: ne,
                curve: CurveRef(e.curve.0 + curve_offset),
                vertices: [vmap[&e.vertices[0].value()], vmap[&e.vertices[1].value()]],
                tolerance: e.tolerance,
            });
        }
        for sh in &solid.shells {
            let faces = sh
                .faces
                .iter()
                .map(|f| Face {
                    id: builder.id(),
                    surface: SurfaceRef(f.surface.0 + surf_offset),
                    sense: f.sense,
                    loops: f
                        .loops
                        .iter()
                        .map(|l| Loop {
                            coedges: l
                                .coedges
                                .iter()
                                .map(|c| Coedge {
                                    edge: emap[&c.edge.value()],
                                    sense: c.sense,
                                    pcurve: c.pcurve.clone(),
                                })
                                .collect(),
                            internal: l.internal,
                            split: l.split,
                        })
                        .collect(),
                    domain: f.domain,
                    tolerance: f.tolerance,
                })
                .collect();
            shells.push(Shell { faces });
        }
    }

    let body = Body {
        id: builder.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells,
        surfaces,
        curves,
        edges,
        vertices,
        tolerance,
    };
    validate(&body).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;
    Ok(body)
}

fn flip_sense(sense: Sense) -> Sense {
    match sense {
        Sense::Forward => Sense::Reversed,
        Sense::Reversed => Sense::Forward,
    }
}

fn reverse_pcurve(pc: &PCurve) -> PCurve {
    match pc {
        PCurve::Line2 { from, to } => PCurve::Line2 {
            from: *to,
            to: *from,
        },
        PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => PCurve::Circle2 {
            centre: *centre,
            radius: *radius,
            start: start + span,
            span: -span,
        },
        PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => PCurve::Ellipse2 {
            centre: *centre,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span,
            span: -span,
        },
        PCurve::Nurbs2(nurbs) => {
            let mut control = nurbs.control.clone();
            control.reverse();
            let mut weights = nurbs.weights.clone();
            weights.reverse();
            let k_min = nurbs.knots.first().copied().unwrap_or(0.0);
            let k_max = nurbs.knots.last().copied().unwrap_or(1.0);
            let knots = nurbs
                .knots
                .iter()
                .rev()
                .map(|&k| k_max + k_min - k)
                .collect();
            PCurve::Nurbs2(NurbsCurve2 {
                degree: nurbs.degree,
                control,
                weights,
                knots,
            })
        }
    }
}

fn sorted_outer_edge_ids(face: &Face) -> Vec<u64> {
    let mut ids: Vec<u64> = face
        .loops
        .first()
        .map(|l| l.coedges.iter().map(|c| c.edge.value()).collect())
        .unwrap_or_default();
    ids.sort_unstable();
    ids
}

fn face_sample_point(face: &Face, edges: &[Edge], curves: &[CurveDef]) -> Option<Point3> {
    let coedges = &face.loops.first()?.coedges;
    if coedges.is_empty() {
        return None;
    }
    let mut sum = Vector3::new(0.0, 0.0, 0.0);
    let mut count = 0usize;
    for c in coedges {
        if let Some(edge) = edges.iter().find(|e| e.id == c.edge) {
            let p = curves[edge.curve.0].point_at(0.5);
            sum = sum + Vector3::from(p);
            count += 1;
        }
    }
    (count > 0).then(|| Point3::new(0.0, 0.0, 0.0) + sum * (1.0 / count as f64))
}

fn surfaces_coincident_at(a: &SurfaceDef, b: &SurfaceDef, sample: Point3, tol: f64) -> bool {
    match (a, b) {
        (
            SurfaceDef::Plane {
                origin: oa,
                normal: na,
            },
            SurfaceDef::Plane {
                origin: ob,
                normal: nb,
            },
        ) => {
            let (Some(ua), Some(ub)) = (na.normalized(), nb.normalized()) else {
                return false;
            };
            if ua.dot(ub).abs() < 1.0 - 1e-4 {
                return false;
            }
            (Vector3::from(*oa) - Vector3::from(*ob)).dot(ub).abs() <= tol * 4.0
        }
        _ => {
            let reach = tol.max(1e-6);
            let da = SurfaceEval::closest_point(a, sample, None, reach)
                .map(|p| p.distance)
                .unwrap_or(f64::INFINITY);
            let db = SurfaceEval::closest_point(b, sample, None, reach)
                .map(|p| p.distance)
                .unwrap_or(f64::INFINITY);
            da <= tol * 4.0 && db <= tol * 4.0
        }
    }
}

fn assemble_non_manifold_from_bodies(
    bodies: &[&Body],
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    valid_tolerance(tolerance)?;
    if bodies.is_empty() {
        return Err(refuse(
            "non-manifold assembly requires at least one volume or sheet cell".to_owned(),
        ));
    }

    let mut builder = Builder::new();
    let mut surfaces: Vec<SurfaceDef> = Vec::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut edge_buckets: BTreeMap<(u64, u64), Vec<usize>> = BTreeMap::new();
    let mut faces: Vec<Face> = Vec::new();
    let mut face_buckets: BTreeMap<Vec<u64>, Vec<usize>> = BTreeMap::new();

    for body in bodies {
        let mut vmap: BTreeMap<u64, usize> = BTreeMap::new();
        for v in &body.vertices {
            let existing = vertices
                .iter()
                .position(|ex| ex.point.distance(v.point) <= tolerance.linear);
            let idx = if let Some(idx) = existing {
                vertices[idx].tolerance.linear =
                    vertices[idx].tolerance.linear.max(v.tolerance.linear);
                idx
            } else {
                let idx = vertices.len();
                vertices.push(Vertex {
                    id: builder.id(),
                    point: v.point,
                    tolerance: v.tolerance,
                });
                idx
            };
            vmap.insert(v.id.value(), idx);
        }

        let mut emap: BTreeMap<u64, (EntityId, bool)> = BTreeMap::new();
        for e in &body.edges {
            let v0_idx = vmap[&e.vertices[0].value()];
            let v1_idx = vmap[&e.vertices[1].value()];
            let v0 = vertices[v0_idx].id;
            let v1 = vertices[v1_idx].id;
            let key = if v0.value() <= v1.value() {
                (v0.value(), v1.value())
            } else {
                (v1.value(), v0.value())
            };
            let src_curve = &body.curves[e.curve.0];
            let mid = src_curve.point_at(0.5);
            let q1 = src_curve.point_at(0.25);
            let q3 = src_curve.point_at(0.75);

            let mut matched: Option<(usize, bool)> = None;
            if let Some(candidates) = edge_buckets.get(&key) {
                for &cand_idx in candidates {
                    let cand_edge = &edges[cand_idx];
                    let cand_curve = &curves[cand_edge.curve.0];
                    let merge_tol = tolerance
                        .linear
                        .max(cand_edge.tolerance.linear)
                        .max(e.tolerance.linear)
                        * 2.0;
                    if cand_curve.point_at(0.5).distance(mid) > merge_tol {
                        continue;
                    }
                    let same_endpoints = cand_edge.vertices == [v0, v1];
                    let rev_endpoints = cand_edge.vertices == [v1, v0];
                    if same_endpoints && cand_curve.point_at(0.25).distance(q1) <= merge_tol {
                        matched = Some((cand_idx, false));
                        break;
                    }
                    if rev_endpoints && cand_curve.point_at(0.25).distance(q3) <= merge_tol {
                        matched = Some((cand_idx, true));
                        break;
                    }
                }
            }

            let (edge_id, flipped) = if let Some((cand_idx, flipped)) = matched {
                edges[cand_idx].tolerance.linear =
                    edges[cand_idx].tolerance.linear.max(e.tolerance.linear);
                (edges[cand_idx].id, flipped)
            } else {
                let c_idx = curves.len();
                curves.push(src_curve.clone());
                let new_id = builder.id();
                let e_idx = edges.len();
                edges.push(Edge {
                    id: new_id,
                    curve: CurveRef(c_idx),
                    vertices: [v0, v1],
                    tolerance: e.tolerance,
                });
                edge_buckets.entry(key).or_default().push(e_idx);
                (new_id, false)
            };
            emap.insert(e.id.value(), (edge_id, flipped));
        }

        for sh in &body.shells {
            for f in &sh.faces {
                let src_surface = &body.surfaces[f.surface.0];
                let loops: Vec<Loop> = f
                    .loops
                    .iter()
                    .map(|l| Loop {
                        coedges: l
                            .coedges
                            .iter()
                            .map(|c| {
                                let (merged_edge_id, flipped) = emap[&c.edge.value()];
                                let sense = if flipped {
                                    flip_sense(c.sense)
                                } else {
                                    c.sense
                                };
                                let merged_edge = edges
                                    .iter()
                                    .find(|ed| ed.id == merged_edge_id)
                                    .expect("merged edge exists");
                                let merged_curve = &curves[merged_edge.curve.0];
                                let pcurve = c.pcurve.as_ref().and_then(|pc| {
                                    let candidate = if flipped {
                                        reverse_pcurve(pc)
                                    } else {
                                        pc.clone()
                                    };
                                    pcurve::agrees(
                                        src_surface,
                                        merged_curve,
                                        &candidate,
                                        merged_edge.tolerance.linear,
                                    )
                                    .then_some(candidate)
                                });
                                Coedge {
                                    edge: merged_edge_id,
                                    sense,
                                    pcurve,
                                }
                            })
                            .collect(),
                        internal: l.internal,
                        split: l.split,
                    })
                    .collect();

                let mut candidate_face = Face {
                    id: builder.id(),
                    surface: SurfaceRef(0),
                    sense: f.sense,
                    loops,
                    domain: f.domain,
                    tolerance: f.tolerance,
                };
                let edge_key = sorted_outer_edge_ids(&candidate_face);
                let sample = face_sample_point(&candidate_face, &edges, &curves);
                let is_duplicate = sample.is_some_and(|pt| {
                    face_buckets.get(&edge_key).is_some_and(|existing_indices| {
                        existing_indices.iter().any(|&ex_idx| {
                            let ex_surf = &surfaces[faces[ex_idx].surface.0];
                            surfaces_coincident_at(ex_surf, src_surface, pt, tolerance.linear)
                        })
                    })
                });
                if is_duplicate {
                    continue;
                }

                let surf_idx = surfaces.len();
                surfaces.push(src_surface.clone());
                candidate_face.surface = SurfaceRef(surf_idx);
                let f_idx = faces.len();
                faces.push(candidate_face);
                face_buckets.entry(edge_key).or_default().push(f_idx);
            }
        }
    }

    // Enforce tolerance order: tol(vertex) >= tol(edge) >= tol(face).
    let edge_tols: BTreeMap<u64, f64> = edges
        .iter()
        .map(|e| (e.id.value(), e.tolerance.linear))
        .collect();
    for face in &mut faces {
        for l in &face.loops {
            for c in &l.coedges {
                if let Some(&etol) = edge_tols.get(&c.edge.value()) {
                    face.tolerance.linear = face.tolerance.linear.min(etol);
                }
            }
        }
    }
    let mut vert_min_tol: BTreeMap<u64, f64> = BTreeMap::new();
    for edge in &edges {
        for vid in edge.vertices {
            vert_min_tol
                .entry(vid.value())
                .and_modify(|t| *t = (*t).max(edge.tolerance.linear))
                .or_insert(edge.tolerance.linear);
        }
    }
    for v in &mut vertices {
        if let Some(&etol) = vert_min_tol.get(&v.id.value()) {
            v.tolerance.linear = v.tolerance.linear.max(etol);
        }
    }

    let body = Body {
        id: builder.id(),
        kind: BodyKind::NonManifold,
        sweep: None,
        shells: vec![Shell { faces }],
        surfaces,
        curves,
        edges,
        vertices,
        tolerance,
    };
    validate(&body).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;
    Ok(body)
}

/// Assemble all volume and sheet cells from a [`CellularPartitionResult`] into a single
/// validated [`BodyKind::NonManifold`] complex that shares internal partition faces and seam edges.
pub fn assemble_non_manifold_complex(
    partition: &CellularPartitionResult,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let mut bodies: Vec<&Body> =
        Vec::with_capacity(partition.volumes.len() + partition.sheets.len());
    bodies.extend(partition.volumes.iter().map(|v| &v.body));
    bodies.extend(partition.sheets.iter().map(|s| &s.body));
    assemble_non_manifold_from_bodies(&bodies, tolerance)
}

/// Filter and recombine selected cells from a [`CellularPartitionResult`] into one valid [`Body`].
pub fn select_cells(
    partition: &CellularPartitionResult,
    rules: &[SelectiveKeepRule],
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    valid_tolerance(tolerance)?;

    let has_only_volumes = rules.contains(&SelectiveKeepRule::KeepOnlyVolumes);
    let has_all_volumes = rules.contains(&SelectiveKeepRule::KeepAllVolumes);
    let has_sheets = rules.contains(&SelectiveKeepRule::KeepSheets);
    let has_wires = rules.contains(&SelectiveKeepRule::KeepWires);
    let has_assemble_non_manifold = rules.contains(&SelectiveKeepRule::AssembleNonManifold);
    let has_origin_filter = rules
        .iter()
        .any(|r| matches!(r, SelectiveKeepRule::KeepOrigins(_)));

    let keep_volumes = rules.is_empty()
        || has_only_volumes
        || has_all_volumes
        || has_assemble_non_manifold
        || (has_origin_filter && !has_sheets && !has_wires)
        || (!has_sheets && !has_wires);
    let keep_sheets =
        !has_only_volumes && (has_sheets || has_assemble_non_manifold || has_origin_filter);
    let keep_wires =
        !has_only_volumes && !has_assemble_non_manifold && (has_wires || has_origin_filter);

    let sel_volumes: Vec<&CellVolume> = if keep_volumes {
        partition
            .volumes
            .iter()
            .filter(|v| origin_matches_rules(&v.origin, rules))
            .collect()
    } else {
        Vec::new()
    };

    let sel_sheets: Vec<&CellSheet> = if keep_sheets {
        partition
            .sheets
            .iter()
            .filter(|s| {
                has_sheets || has_assemble_non_manifold || origin_matches_rules(&s.origin, rules)
            })
            .filter(|s| origin_matches_rules(&s.origin, rules))
            .collect()
    } else {
        Vec::new()
    };

    let sel_wires: Vec<&CellWire> = if keep_wires {
        partition
            .wires
            .iter()
            .filter(|w| has_wires || origin_matches_rules(&w.origin, rules))
            .filter(|w| origin_matches_rules(&w.origin, rules))
            .collect()
    } else {
        Vec::new()
    };

    if has_assemble_non_manifold {
        let mut bodies: Vec<&Body> = Vec::with_capacity(sel_volumes.len() + sel_sheets.len());
        bodies.extend(sel_volumes.iter().map(|v| &v.body));
        bodies.extend(sel_sheets.iter().map(|s| &s.body));
        if bodies.is_empty() {
            return Err(refuse(
                "selective cell rules matched no volume, sheet, or wire cells".to_owned(),
            ));
        }
        return assemble_non_manifold_from_bodies(&bodies, tolerance);
    }

    if !sel_volumes.is_empty() {
        let mut acc = sel_volumes[0].body.clone();
        let mut unmerged: Vec<&Body> = Vec::new();
        for vol in &sel_volumes[1..] {
            if aabb_overlaps(&acc, &vol.body, tolerance.linear * 8.0)
                && let Ok(fused) = general_fuse_with_options(
                    &acc,
                    &vol.body,
                    BooleanOperation::Union,
                    FuseOptions::default(),
                    tolerance,
                )
            {
                acc = fused.body;
                continue;
            }
            unmerged.push(&vol.body);
        }
        if unmerged.is_empty() {
            return Ok(acc);
        }
        let mut all = Vec::with_capacity(1 + unmerged.len());
        all.push(&acc);
        all.extend(unmerged);
        return combine_multi_shell_solid(&all, tolerance);
    }

    if !sel_sheets.is_empty() {
        let sheet_bodies: Vec<&Body> = sel_sheets.iter().map(|s| &s.body).collect();
        return assemble_sheet_bodies(&sheet_bodies, tolerance);
    }

    if !sel_wires.is_empty() {
        let wire_bodies: Vec<&Body> = sel_wires.iter().map(|w| &w.body).collect();
        return assemble_wire_bodies(&wire_bodies, tolerance);
    }

    Err(refuse(
        "selective cell rules matched no volume, sheet, or wire cells".to_owned(),
    ))
}
