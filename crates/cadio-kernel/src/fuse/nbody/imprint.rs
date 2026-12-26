//! Stage 1–3 of simultaneous N-body partitioning:
//! - Global BVH broad-phase across all `(operand_k, face_f)`
//! - All-pairs SSI in canonical geometric order (operand-order invariant)
//! - Shared triple-intersection vertex clustering, 3-surface Newton refinement, and pre-split
//!   curve synchronization
//! - Single-pass multi-operand UV face splitting

use super::*;

/// A single tangent line contact between two faces of two distinct operands.
#[derive(Clone)]
pub(super) struct NBodyTangentContact {
    pub(super) operands: [usize; 2],
    pub(super) origins: [usize; 2],
    probes: [[(f64, f64); 2]; 2],
    retained: [[bool; 2]; 2],
}

impl NBodyTangentContact {
    fn new(
        operands: [usize; 2],
        origins: [usize; 2],
        first: (&SurfaceDef, &SplitCurve),
        second: (&SurfaceDef, &SplitCurve),
        tol: Tolerance,
    ) -> Option<Self> {
        let make_probes = |(surface, cut): (&SurfaceDef, &SplitCurve)| {
            let p = cut.pcurve.point_at(0.5);
            let along = cut.curve_3d.point_at(1.0) - cut.curve_3d.point_at(0.0);
            let sample = surface.eval(p.x, p.y);
            let (u, v) = (-along.dot(sample.dv), along.dot(sample.du));
            let length = (sample.du * u + sample.dv * v).length();
            if !length.is_finite() || length <= 0.0 {
                return None;
            }
            let step = 8.0 * tol.linear() / length;
            Some([
                (p.x - step * u, p.y - step * v),
                (p.x + step * u, p.y + step * v),
            ])
        };
        Some(Self {
            operands,
            origins,
            probes: [make_probes(first)?, make_probes(second)?],
            retained: [[false; 2]; 2],
        })
    }

    pub(super) fn mark_and_check_pinch(
        &mut self,
        operand: usize,
        origin: usize,
        body: &Body,
        face: &Face,
        tol: Tolerance,
    ) -> Option<bool> {
        let slot = if self.operands[0] == operand && self.origins[0] == origin {
            0
        } else if self.operands[1] == operand && self.origins[1] == origin {
            1
        } else {
            return Some(false);
        };
        let trim = crate::classify::PreparedFaceTrim::new(body, face, tol)?;
        for (covered, uv) in self.retained[slot].iter_mut().zip(self.probes[slot]) {
            *covered |= trim.contains_uv(uv);
        }
        Some(self.retained == [[true; 2]; 2])
    }
}

/// A tagged cut on `(operand, face)` recording which partner `(partner_k, partner_f)` produced it.
struct TaggedCut {
    partner: (usize, usize),
    cut: SplitCurve,
}

/// Per-operand map from local face index to coincident `(partner_k, partner_f, effective_same_sense)`.
pub(super) type CoincidentFaceMap = BTreeMap<usize, Vec<(usize, usize, bool)>>;

/// Complete output of the global broad-phase, all-pairs SSI, triple-vertex clustering, and
/// single-pass per-face splitting stages.
pub(super) struct ImprintedNBody {
    pub(super) prepared: Vec<Prepared>,
    /// `coincident[k][f]` lists `(partner_k, partner_f, effective_same_sense)`.
    pub(super) coincident: Vec<CoincidentFaceMap>,
    pub(super) work: Vec<Vec<WorkFace>>,
    pub(super) sheets: Vec<Body>,
    pub(super) contacts: Vec<NBodyTangentContact>,
}

pub(super) fn imprint_nbody(
    bodies: &[&Body],
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<ImprintedNBody, KernelError> {
    let refuse = |reason: String| KernelError::unsupported(Capability::Boolean(operation), reason);
    let n = bodies.len();
    let prepared = prepare_nbody(bodies, tolerance)?;

    // 1. Global BVH broad-phase across all `(operand_k, face_f)` boxes.
    let mut entries: Vec<(usize, usize, Aabb3)> = Vec::new();
    let mut bvh_boxes: Vec<(usize, Aabb3)> = Vec::new();
    for (k, prep) in prepared.iter().enumerate() {
        let bounds = face_bounds(&prep.body, &prep.faces, tolerance)?;
        for (f, aabb) in bounds.into_iter().enumerate() {
            let gid = entries.len();
            entries.push((k, f, aabb));
            bvh_boxes.push((gid, aabb));
        }
    }
    let bvh = Bvh::build(&bvh_boxes);

    let mut pairs: Vec<((usize, usize), (usize, usize))> = Vec::new();
    for (gid_a, &(k1, f1, aabb_a)) in entries.iter().enumerate() {
        for gid_b in bvh.query_aabb(aabb_a) {
            if gid_b <= gid_a {
                continue;
            }
            let (k2, f2, aabb_b) = entries[gid_b];
            if k1 == k2 || !aabb_a.intersects(&aabb_b) {
                continue;
            }
            if k1 < k2 {
                pairs.push(((k1, f1), (k2, f2)));
            } else {
                pairs.push(((k2, f2), (k1, f1)));
            }
        }
    }
    pairs.sort_unstable();
    pairs.dedup();

    // Precompute canonical geometric face keys for operand-order-invariant SSI ordering.
    let face_keys: Vec<Vec<FaceGeomKey>> = prepared
        .iter()
        .enumerate()
        .map(|(k, prep)| {
            let mut keys = Vec::with_capacity(prep.faces.len());
            for (f, &fid) in prep.faces.iter().enumerate() {
                let aabb = entries
                    .iter()
                    .find(|&&(ek, ef, _)| ek == k && ef == f)
                    .map(|&(_, _, b)| b)
                    .unwrap_or_else(|| {
                        Aabb3::new(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 0.0))
                    });
                keys.push(face_geom_key(&prep.body, fid, aabb));
            }
            keys
        })
        .collect();

    // 2. All-pairs SSI in canonical geometric order.
    let mut tagged_cuts: Vec<Vec<Vec<TaggedCut>>> = prepared
        .iter()
        .map(|p| (0..p.faces.len()).map(|_| Vec::new()).collect())
        .collect();
    let mut coincident: Vec<CoincidentFaceMap> = (0..n).map(|_| BTreeMap::new()).collect();
    let mut contacts: Vec<NBodyTangentContact> = Vec::new();

    for ((k1, f1), (k2, f2)) in pairs {
        let swapped = face_keys[k2][f2] < face_keys[k1][f1];
        let ((ka, fa), (kb, fb)) = if swapped {
            ((k2, f2), (k1, f1))
        } else {
            ((k1, f1), (k2, f2))
        };

        let body_a = &prepared[ka].body;
        let body_b = &prepared[kb].body;
        let Some(face_a) = find_face(body_a, prepared[ka].faces[fa]) else {
            continue;
        };
        let Some(face_b) = find_face(body_b, prepared[kb].faces[fb]) else {
            continue;
        };
        let (Some(surface_a), Some(surface_b)) = (
            body_a.surface(face_a.surface),
            body_b.surface(face_b.surface),
        ) else {
            continue;
        };
        let (Some(domain_a), Some(domain_b)) = (
            face_domain(body_a, face_a, tolerance),
            face_domain(body_b, face_b, tolerance),
        ) else {
            continue;
        };

        let outcome = intersect_surfaces(surface_a, domain_a, surface_b, domain_b, tolerance)
            .map_err(|error| refuse(error.to_string()))?;

        let coincident_sense = match &outcome {
            SsiOutcome::Coincident { same_sense } => Some(*same_sense),
            SsiOutcome::Disjoint => flat_nurbs_coincident(
                surface_a,
                face_a.domain,
                surface_b,
                face_b.domain,
                tolerance,
            ),
            _ => None,
        };
        if let Some(same_sense) = coincident_sense {
            let effective_same_sense = same_sense ^ (face_a.sense != face_b.sense);
            for cut in rims_into(body_a, face_a, body_b, face_b, tolerance) {
                push_unique_tagged(&mut tagged_cuts[ka][fa], (kb, fb), cut, tolerance);
            }
            for cut in rims_into(body_b, face_b, body_a, face_a, tolerance) {
                push_unique_tagged(&mut tagged_cuts[kb][fb], (ka, fa), cut, tolerance);
            }
            if patches_really_overlap(body_a, face_a, body_b, face_b, tolerance) {
                coincident[ka]
                    .entry(fa)
                    .or_default()
                    .push((kb, fb, effective_same_sense));
                coincident[kb]
                    .entry(fb)
                    .or_default()
                    .push((ka, fa, effective_same_sense));
            }
            continue;
        }

        match outcome {
            SsiOutcome::Coincident { .. } => {}
            SsiOutcome::Transverse { branches } => {
                for branch in &branches {
                    if outside_trim(body_a, face_a, domain_a, branch, tolerance)
                        || outside_trim(body_b, face_b, domain_b, branch, tolerance)
                    {
                        continue;
                    }
                    let (cut_a, cut_b) = section_cuts(surface_a, surface_b, branch, tolerance);
                    push_unique_tagged(&mut tagged_cuts[ka][fa], (kb, fb), cut_a, tolerance);
                    push_unique_tagged(&mut tagged_cuts[kb][fb], (ka, fa), cut_b, tolerance);
                }
            }
            SsiOutcome::TangentLine { origin, direction } => {
                if let Some((cut_a, cut_b)) = tangent_line_cuts(
                    body_a, face_a, surface_a, domain_a, body_b, face_b, surface_b, domain_b,
                    origin, direction, tolerance,
                ) {
                    if outside_trim_curve(body_a, face_a, domain_a, &cut_a.curve_3d, 0.0, tolerance)
                        || outside_trim_curve(
                            body_b,
                            face_b,
                            domain_b,
                            &cut_b.curve_3d,
                            0.0,
                            tolerance,
                        )
                    {
                        continue;
                    }
                    if let Some(contact) = NBodyTangentContact::new(
                        [ka, kb],
                        [fa, fb],
                        (surface_a, &cut_a),
                        (surface_b, &cut_b),
                        tolerance,
                    ) {
                        contacts.push(contact);
                    }
                    push_unique_tagged(&mut tagged_cuts[ka][fa], (kb, fb), cut_a, tolerance);
                    push_unique_tagged(&mut tagged_cuts[kb][fb], (ka, fa), cut_b, tolerance);
                }
            }
            SsiOutcome::Disjoint | SsiOutcome::TangentPoint { .. } => {}
        }
    }

    // 3. Shared triple-intersection vertex clustering & pre-split imprinting.
    let triple_vertices =
        cluster_and_refine_triple_vertices(&prepared, &tagged_cuts, &face_keys, tolerance);

    let mut cuts: Vec<Vec<Vec<SplitCurve>>> = Vec::with_capacity(n);
    for (k, prep) in prepared.iter().enumerate() {
        let mut op_cuts = Vec::with_capacity(prep.faces.len());
        for (f, &fid) in prep.faces.iter().enumerate() {
            let surface =
                find_face(&prep.body, fid).and_then(|face| prep.body.surface(face.surface));
            let mut face_cuts: Vec<SplitCurve> = Vec::new();
            for tc in &tagged_cuts[k][f] {
                if !triple_vertices.is_empty()
                    && let Some(surf) = surface
                {
                    let pieces =
                        split_cut_at_triple_vertices(&tc.cut, surf, &triple_vertices, tolerance);
                    for piece in pieces {
                        push_unique_cut(&mut face_cuts, piece, tolerance);
                    }
                } else {
                    push_unique_cut(&mut face_cuts, tc.cut.clone(), tolerance);
                }
            }
            // Canonical geometric cut order ensures operand-order-invariant face splitting.
            face_cuts.sort_by_key(cut_geom_key);
            op_cuts.push(face_cuts);
        }
        cuts.push(op_cuts);
    }

    // 4. Single-pass multi-operand UV face splitting for every operand.
    let mut sheets: Vec<Body> = Vec::new();
    let mut work: Vec<Vec<WorkFace>> = Vec::with_capacity(n);
    for k in 0..n {
        let side = if k == 0 { Side::Left } else { Side::Right };
        let w = split_side(
            side,
            &prepared[k].body,
            &prepared[k].faces,
            &cuts[k],
            &mut sheets,
            operation,
            tolerance,
        )?;
        work.push(w);
    }

    Ok(ImprintedNBody {
        prepared,
        coincident,
        work,
        sheets,
        contacts,
    })
}

fn prepare_nbody(bodies: &[&Body], tolerance: Tolerance) -> Result<Vec<Prepared>, KernelError> {
    let mut out = Vec::with_capacity(bodies.len());
    for &src in bodies {
        let mut body = src.clone();
        pcurve::fill_pcurves(&mut body);
        close_untrimmed(&mut body, tolerance)?;
        pcurve::fill_pcurves(&mut body);
        subdivide_line_pcurves(&mut body);
        for face in body.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
            if let Some(mut domain) = face.domain
                && let Some(surface) = body.surfaces.get(face.surface.0)
            {
                let (period_u, period_v) = surface.period();
                let mut shifted = false;
                if let Some(period) = period_u
                    && period.is_finite()
                    && period > 0.0
                    && domain.u0.abs() > 2.0 * period
                {
                    let shift = (domain.u0 / period).floor() * period;
                    domain.u0 -= shift;
                    domain.u1 -= shift;
                    shifted = true;
                }
                if let Some(period) = period_v
                    && period.is_finite()
                    && period > 0.0
                    && domain.v0.abs() > 2.0 * period
                {
                    let shift = (domain.v0 / period).floor() * period;
                    domain.v0 -= shift;
                    domain.v1 -= shift;
                    shifted = true;
                }
                if shifted {
                    face.domain = Some(domain);
                }
            }
            if let Some(domain) = face.domain
                && matches!(
                    body.surfaces.get(face.surface.0),
                    Some(SurfaceDef::Plane { .. })
                )
                && face
                    .loops
                    .iter()
                    .flat_map(|l| &l.coedges)
                    .filter_map(|c| c.pcurve.as_ref())
                    .any(|pc| {
                        let p = pc.point_at(0.0);
                        p.x < domain.u0 - tolerance.linear()
                            || p.x > domain.u1 + tolerance.linear()
                            || p.y < domain.v0 - tolerance.linear()
                            || p.y > domain.v1 + tolerance.linear()
                    })
            {
                face.domain = None;
            }
        }
        stamp_domains(&mut body, tolerance);
        let faces = body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .map(|face| face.id)
            .collect();
        out.push(Prepared { body, faces });
    }
    Ok(out)
}

fn find_face(body: &Body, id: EntityId) -> Option<&Face> {
    body.shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| face.id == id)
}

fn push_unique_tagged(
    target: &mut Vec<TaggedCut>,
    partner: (usize, usize),
    cut: SplitCurve,
    tolerance: Tolerance,
) {
    if target
        .iter()
        .any(|existing| curve_contained_in(&cut.curve_3d, &existing.cut.curve_3d, tolerance))
    {
        return;
    }
    target.retain(|existing| !curve_contained_in(&existing.cut.curve_3d, &cut.curve_3d, tolerance));
    target.push(TaggedCut { partner, cut });
}

// ---------------------------------------------------------------------------------------------
// Canonical geometric keys (operand-order invariance)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct FaceGeomKey {
    surface_tag: u8,
    min: [i64; 3],
    max: [i64; 3],
}

fn quant(v: f64) -> i64 {
    if v.is_finite() {
        (v * 1.0e5).round() as i64
    } else {
        0
    }
}

fn quant_pt(p: Point3) -> [i64; 3] {
    [quant(p.x), quant(p.y), quant(p.z)]
}

fn face_geom_key(body: &Body, face_id: EntityId, aabb: Aabb3) -> FaceGeomKey {
    let surface_tag = find_face(body, face_id)
        .and_then(|f| body.surface(f.surface))
        .map_or(255, |s| match s {
            SurfaceDef::Plane { .. } => 0,
            SurfaceDef::Cylinder { .. } => 1,
            SurfaceDef::Cone { .. } => 2,
            SurfaceDef::Sphere { .. } => 3,
            SurfaceDef::Torus { .. } => 4,
            SurfaceDef::Extrusion { .. } => 5,
            SurfaceDef::Revolution { .. } => 6,
            SurfaceDef::Nurbs(_) => 7,
            SurfaceDef::Offset { .. } => 8,
        });
    FaceGeomKey {
        surface_tag,
        min: quant_pt(aabb.min),
        max: quant_pt(aabb.max),
    }
}

fn cut_geom_key(cut: &SplitCurve) -> ([i64; 3], [i64; 3], [i64; 3]) {
    let p0 = quant_pt(cut.curve_3d.point_at(0.0));
    let p1 = quant_pt(cut.curve_3d.point_at(1.0));
    let mid = quant_pt(cut.curve_3d.point_at(0.5));
    if p0 <= p1 {
        (p0, p1, mid)
    } else {
        (p1, p0, mid)
    }
}

// ---------------------------------------------------------------------------------------------
// Shared triple-intersection vertex clustering & 3-surface Newton refinement
// ---------------------------------------------------------------------------------------------

struct TripleCandidate {
    point: Point3,
    faces: [(usize, usize); 3],
}

fn cluster_and_refine_triple_vertices(
    prepared: &[Prepared],
    tagged_cuts: &[Vec<Vec<TaggedCut>>],
    face_keys: &[Vec<FaceGeomKey>],
    tolerance: Tolerance,
) -> Vec<Point3> {
    let cluster_tol = (tolerance.linear() * 32.0).max(1e-5);
    let mut candidates: Vec<TripleCandidate> = Vec::new();

    for (k, op_cuts) in tagged_cuts.iter().enumerate() {
        for (f, cuts) in op_cuts.iter().enumerate() {
            if cuts.len() < 2 {
                continue;
            }
            for i in 0..cuts.len() {
                for j in (i + 1)..cuts.len() {
                    if cuts[i].partner == cuts[j].partner {
                        continue;
                    }
                    for pt in curve_curve_crossings(
                        &cuts[i].cut.curve_3d,
                        &cuts[j].cut.curve_3d,
                        cluster_tol,
                    ) {
                        candidates.push(TripleCandidate {
                            point: pt,
                            faces: [(k, f), cuts[i].partner, cuts[j].partner],
                        });
                    }
                }
            }
        }
    }

    if candidates.is_empty() {
        return Vec::new();
    }

    // Sort lexicographically by quantized coordinates for deterministic clustering.
    candidates.sort_by_key(|c| quant_pt(c.point));

    struct Cluster {
        sum: Vector3,
        count: usize,
        faces: BTreeSet<(usize, usize)>,
    }

    let mut clusters: Vec<Cluster> = Vec::new();
    for cand in candidates {
        let mut joined = false;
        for cl in &mut clusters {
            let center = Point3::new(0.0, 0.0, 0.0) + cl.sum * (1.0 / cl.count as f64);
            if center.distance(cand.point) <= cluster_tol {
                cl.sum = cl.sum + Vector3::from(cand.point);
                cl.count += 1;
                cl.faces.extend(cand.faces);
                joined = true;
                break;
            }
        }
        if !joined {
            let mut faces = BTreeSet::new();
            faces.extend(cand.faces);
            clusters.push(Cluster {
                sum: Vector3::from(cand.point),
                count: 1,
                faces,
            });
        }
    }

    let mut refined_vertices: Vec<Point3> = Vec::new();
    for cl in clusters {
        let seed = Point3::new(0.0, 0.0, 0.0) + cl.sum * (1.0 / cl.count as f64);
        let mut face_list: Vec<(usize, usize)> = cl.faces.into_iter().collect();
        face_list.sort_by(|&(k1, f1), &(k2, f2)| face_keys[k1][f1].cmp(&face_keys[k2][f2]));
        if face_list.len() < 3 {
            continue;
        }
        let refined =
            refine_cluster_on_three_surfaces(prepared, &face_list, seed, cluster_tol, tolerance)
                .unwrap_or(seed);
        if !refined_vertices
            .iter()
            .any(|p| p.distance(refined) <= cluster_tol)
        {
            refined_vertices.push(refined);
        }
    }
    refined_vertices.sort_by_key(|&p| quant_pt(p));
    refined_vertices
}

fn curve_curve_crossings(a: &CurveDef, b: &CurveDef, tol: f64) -> Vec<Point3> {
    const SEGMENTS: usize = 24;
    let pts_a: Vec<Point3> = (0..=SEGMENTS)
        .map(|s| a.point_at(s as f64 / SEGMENTS as f64))
        .collect();
    let pts_b: Vec<Point3> = (0..=SEGMENTS)
        .map(|s| b.point_at(s as f64 / SEGMENTS as f64))
        .collect();
    let (Some(box_a), Some(box_b)) = (
        Aabb3::from_points(pts_a.iter().copied()),
        Aabb3::from_points(pts_b.iter().copied()),
    ) else {
        return Vec::new();
    };
    let pad = (tol * 8.0).max(1e-4);
    if !box_a.expanded(pad).intersects(&box_b.expanded(pad)) {
        return Vec::new();
    }

    let mut hits: Vec<Point3> = Vec::new();
    for ia in 0..SEGMENTS {
        let seg_a = Aabb3::from_points([pts_a[ia], pts_a[ia + 1]]).map(|bb| bb.expanded(pad));
        let Some(seg_a) = seg_a else { continue };
        for ib in 0..SEGMENTS {
            let seg_b = Aabb3::from_points([pts_b[ib], pts_b[ib + 1]]).map(|bb| bb.expanded(pad));
            let Some(seg_b) = seg_b else { continue };
            if !seg_a.intersects(&seg_b) {
                continue;
            }
            let ta0 = ia as f64 / SEGMENTS as f64;
            let ta1 = (ia + 1) as f64 / SEGMENTS as f64;
            let tb0 = ib as f64 / SEGMENTS as f64;
            let tb1 = (ib + 1) as f64 / SEGMENTS as f64;
            if let Some((ta, tb, dist)) = refine_curve_pair_min(a, (ta0, ta1), b, (tb0, tb1))
                && dist <= tol
            {
                let pa = a.point_at(ta);
                let pb = b.point_at(tb);
                let mid = Point3::new(
                    0.5 * (pa.x + pb.x),
                    0.5 * (pa.y + pb.y),
                    0.5 * (pa.z + pb.z),
                );
                if !hits.iter().any(|h| h.distance(mid) <= tol * 4.0) {
                    hits.push(mid);
                }
            }
        }
    }
    hits
}

fn refine_curve_pair_min(
    a: &CurveDef,
    range_a: (f64, f64),
    b: &CurveDef,
    range_b: (f64, f64),
) -> Option<(f64, f64, f64)> {
    let mut ta = 0.5 * (range_a.0 + range_a.1);
    let mut tb = 0.5 * (range_b.0 + range_b.1);
    let golden = (5.0_f64.sqrt() - 1.0) * 0.5;
    let golden_min = |f: &dyn Fn(f64) -> f64, mut lo: f64, mut hi: f64| -> f64 {
        for _ in 0..24 {
            let x1 = hi - (hi - lo) * golden;
            let x2 = lo + (hi - lo) * golden;
            if f(x1) <= f(x2) {
                hi = x2;
            } else {
                lo = x1;
            }
        }
        0.5 * (lo + hi)
    };
    let mut prev_dist = a.point_at(ta).distance(b.point_at(tb));
    for _ in 0..8 {
        let pb = b.point_at(tb);
        ta = golden_min(&|t| a.point_at(t).distance(pb), range_a.0, range_a.1);
        let pa = a.point_at(ta);
        tb = golden_min(&|t| b.point_at(t).distance(pa), range_b.0, range_b.1);
        let dist = a.point_at(ta).distance(b.point_at(tb));
        if (prev_dist - dist).abs() <= 1e-13 {
            prev_dist = dist;
            break;
        }
        prev_dist = dist;
    }
    Some((ta, tb, prev_dist))
}

fn refine_cluster_on_three_surfaces(
    prepared: &[Prepared],
    faces: &[(usize, usize)],
    seed: Point3,
    cluster_tol: f64,
    tolerance: Tolerance,
) -> Option<Point3> {
    let surfs: Vec<(&SurfaceDef, Option<Domain>, Vector3)> = faces
        .iter()
        .filter_map(|&(k, f)| {
            let body = &prepared[k].body;
            let face = find_face(body, prepared[k].faces[f])?;
            let surf = body.surface(face.surface)?;
            let proj = surf.closest_point(seed, face.domain, tolerance.linear().max(1e-9))?;
            if proj.distance > cluster_tol * 4.0 {
                return None;
            }
            let normal = surf.eval(proj.u, proj.v).normal.normalized()?;
            Some((surf, face.domain, normal))
        })
        .collect();
    if surfs.len() < 3 {
        return None;
    }
    // Choose the canonical triple with the largest determinant |n0 · (n1 × n2)|.
    let mut best: Option<(f64, usize, usize, usize)> = None;
    for i in 0..surfs.len() {
        for j in (i + 1)..surfs.len() {
            for l in (j + 1)..surfs.len() {
                let det = surfs[i].2.dot(surfs[j].2.cross(surfs[l].2)).abs();
                if det > 1e-4 && best.is_none_or(|(d, _, _, _)| det > d) {
                    best = Some((det, i, j, l));
                }
            }
        }
    }
    let (_, i0, i1, i2) = best?;
    let triple = [
        (surfs[i0].0, surfs[i0].1),
        (surfs[i1].0, surfs[i1].1),
        (surfs[i2].0, surfs[i2].1),
    ];

    let mut p = seed;
    let lin = tolerance.linear().max(1e-12);
    for _ in 0..12 {
        let mut normals = [Vector3::new(0.0, 0.0, 0.0); 3];
        let mut rhs = [0.0_f64; 3];
        let mut max_err = 0.0_f64;
        for (idx, &(surf, domain)) in triple.iter().enumerate() {
            let proj = surf.closest_point(p, domain, lin)?;
            max_err = max_err.max(proj.distance);
            let n = surf.eval(proj.u, proj.v).normal.normalized()?;
            normals[idx] = n;
            rhs[idx] = (proj.point - p).dot(n);
        }
        if max_err <= lin * 0.1 {
            break;
        }
        let step = solve_3x3(normals, rhs)?;
        if step.length() > cluster_tol * 2.0 {
            return None;
        }
        p = p + step;
        if p.distance(seed) > cluster_tol * 2.0 {
            return None;
        }
    }
    let ok = triple.iter().all(|&(surf, domain)| {
        surf.closest_point(p, domain, lin)
            .is_some_and(|proj| proj.distance <= lin * 2.0)
    });
    ok.then_some(p)
}

fn solve_3x3(rows: [Vector3; 3], rhs: [f64; 3]) -> Option<Vector3> {
    let det = rows[0].dot(rows[1].cross(rows[2]));
    if !det.is_finite() || det.abs() <= 1e-12 {
        return None;
    }
    let c0 = rows[1].cross(rows[2]);
    let c1 = rows[2].cross(rows[0]);
    let c2 = rows[0].cross(rows[1]);
    let sol = (c0 * rhs[0] + c1 * rhs[1] + c2 * rhs[2]) * (1.0 / det);
    (sol.x.is_finite() && sol.y.is_finite() && sol.z.is_finite()).then_some(sol)
}

fn split_cut_at_triple_vertices(
    cut: &SplitCurve,
    surface: &SurfaceDef,
    triple_vertices: &[Point3],
    tolerance: Tolerance,
) -> Vec<SplitCurve> {
    let hit_tol = (tolerance.linear() * 16.0).max(1e-6);
    let mut params: Vec<(f64, Point3)> = Vec::new();
    let start = cut.curve_3d.point_at(0.0);
    let end = cut.curve_3d.point_at(1.0);
    for &pt in triple_vertices {
        if pt.distance(start) <= hit_tol || pt.distance(end) <= hit_tol {
            continue;
        }
        if crate::validate::distance_to_curve(&cut.curve_3d, pt) > hit_tol {
            continue;
        }
        let Some(t) = nearest_parameter(&cut.curve_3d, pt) else {
            continue;
        };
        if !(1e-4..=1.0 - 1e-4).contains(&t) {
            continue;
        }
        if params
            .iter()
            .any(|&(existing, _)| (existing - t).abs() <= 1e-4)
        {
            continue;
        }
        params.push((t, pt));
    }
    if params.is_empty() {
        return vec![cut.clone()];
    }
    params.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut bounds = Vec::with_capacity(params.len() + 2);
    bounds.push(0.0);
    bounds.extend(params.iter().map(|&(t, _)| t));
    bounds.push(1.0);

    let mut pieces = Vec::with_capacity(bounds.len() - 1);
    for pair in bounds.windows(2) {
        let (t0, t1) = (pair[0], pair[1]);
        if t1 - t0 <= 1e-6 {
            continue;
        }
        let (Some(sub_c), Some(sub_pc)) = (
            curve_sub(&cut.curve_3d, t0, t1),
            pcurve_sub(&cut.pcurve, t0, t1),
        ) else {
            return vec![cut.clone()];
        };
        if !pcurve::agrees(surface, &sub_c, &sub_pc, tolerance.linear() * 4.0) {
            return vec![cut.clone()];
        }
        pieces.push(SplitCurve::new(sub_c, sub_pc, false));
    }
    if pieces.is_empty() {
        vec![cut.clone()]
    } else {
        pieces
    }
}
