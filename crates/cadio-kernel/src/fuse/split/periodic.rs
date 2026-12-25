//! Interior trims on a complete periodic cylindrical band.
//!
//! A complete cylindrical band is bounded by two disjoint winding-`±2π` rims (each a single
//! closed curve or a head-to-tail chain of `Circle`, `Ellipse`, or `Nurbs` coedges, optionally
//! joined in one loop by a doubled axial seam edge) plus zero or more zero-winding internal
//! hole loops.
//!
//! Closed interior cuts partition the band directly without introducing artificial seam splits:
//! - A loop winding once around the cylinder (`|Δu| = 2π`) separates two sub-bands.
//! - A zero-winding loop (`Δu = 0`) punches a disk cell and becomes an internal hole in its
//!   containing sub-band.
//! - Existing internal holes are preserved and routed to their containing sub-bands.
//!
//! Whenever any cut intersects an existing rim, an existing hole, or another cut, this fast path
//! returns `None` so full 2D arrangement imprinting (`face_split`) handles the intersection.

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use super::*;

mod geom;
use geom::{
    RingUv, band_interior_probe, canonical_sense, disk_interior_probe, hole_strictly_in_band,
    holes_mutually_disjoint, winding_rim_strictly_below,
};

type Partition = (Body, Vec<(EntityId, Option<Point3>)>);

struct ExistingRing {
    coedges: Vec<Coedge>,
    ring: RingUv,
    all_flat_circles: bool,
}

struct CutRing<'a> {
    cut: &'a SplitCurve,
    ring: RingUv,
}

pub(super) fn partition(
    body: &Body,
    face: &Face,
    cuts: &[SplitCurve],
    tolerance: Tolerance,
) -> Option<Partition> {
    let surface = body.surface(face.surface)?;
    let SurfaceDef::Cylinder {
        origin,
        axis,
        radius,
    } = *surface
    else {
        return None;
    };
    let axis = axis.normalized()?;
    if !(radius.is_finite() && radius > 0.0) || cuts.is_empty() {
        return None;
    }
    let ang_tol = tolerance.angular().max(1e-6);
    let lin_tol = tolerance.linear().max(1e-9);

    let (low_rim, high_rim, existing_holes) =
        extract_band(body, face, surface, origin, axis, radius, ang_tol, lin_tol)?;

    let mut dividers: Vec<CutRing<'_>> = Vec::new();
    let mut disk_cuts: Vec<CutRing<'_>> = Vec::new();
    let mut all_analytic_cuts = true;
    for cut in cuts {
        if !matches!(
            cut.curve_3d,
            CurveDef::Nurbs(_) | CurveDef::Circle { .. } | CurveDef::Ellipse { .. }
        ) {
            return None;
        }
        if matches!(cut.curve_3d, CurveDef::Nurbs(_)) {
            all_analytic_cuts = false;
        }
        let endpoints_closed = cut
            .curve_3d
            .point_at(0.0)
            .distance(cut.curve_3d.point_at(1.0))
            <= (lin_tol * 100.0).max(1e-6);
        if !cut.closed && !endpoints_closed {
            return None;
        }
        if !pcurve::agrees(surface, &cut.curve_3d, &cut.pcurve, tolerance.linear()) {
            return None;
        }
        let ring = RingUv::from_chain(
            surface,
            origin,
            axis,
            radius,
            &[(&cut.curve_3d, true)],
            ang_tol,
        )?;
        if (ring.winding.abs() - TAU).abs() <= ang_tol * 10.0 {
            dividers.push(CutRing { cut, ring });
        } else if ring.winding.abs() <= ang_tol * 10.0
            && ring.u_span() < TAU - ang_tol
            && ring.signed_area.abs() > 1e-12
        {
            disk_cuts.push(CutRing { cut, ring });
        } else {
            return None;
        }
    }

    // Preserve `split_band_levels` (which stamps exact band domains) for pristine flat-circle
    // cylinders cut purely by analytic planar circles/ellipses with no existing holes.
    if !dividers.is_empty()
        && disk_cuts.is_empty()
        && existing_holes.is_empty()
        && face.domain.is_some()
        && low_rim.all_flat_circles
        && high_rim.all_flat_circles
        && all_analytic_cuts
    {
        return None;
    }

    // Order band dividers axially and verify strict per-generator separation across the full chain.
    dividers.sort_by(|a, b| a.ring.v_avg().total_cmp(&b.ring.v_avg()));
    let mut chain: Vec<&RingUv> = Vec::with_capacity(dividers.len() + 2);
    chain.push(&low_rim.ring);
    for divider in &dividers {
        chain.push(&divider.ring);
    }
    chain.push(&high_rim.ring);

    for pair in chain.windows(2) {
        if !winding_rim_strictly_below(pair[0], pair[1], lin_tol, radius) {
            return None;
        }
    }

    // Route every existing internal hole and every new disk cut to its unique enclosing band.
    let band_count = dividers.len() + 1;
    let mut band_existing_holes: Vec<Vec<&ExistingRing>> = vec![Vec::new(); band_count];
    let mut band_new_disks: Vec<Vec<&CutRing<'_>>> = vec![Vec::new(); band_count];

    for hole in &existing_holes {
        let slot = (0..band_count).find(|&k| {
            hole_strictly_in_band(&hole.ring, chain[k], chain[k + 1], lin_tol, radius)
        })?;
        band_existing_holes[slot].push(hole);
    }
    for disk in &disk_cuts {
        let slot = (0..band_count).find(|&k| {
            hole_strictly_in_band(&disk.ring, chain[k], chain[k + 1], lin_tol, radius)
        })?;
        band_new_disks[slot].push(disk);
    }

    // Verify all zero-winding loops within each band are mutually disjoint and non-nested.
    for k in 0..band_count {
        let mut rings: Vec<&RingUv> =
            Vec::with_capacity(band_existing_holes[k].len() + band_new_disks[k].len());
        rings.extend(band_existing_holes[k].iter().map(|h| &h.ring));
        rings.extend(band_new_disks[k].iter().map(|d| &d.ring));
        for i in 0..rings.len() {
            for j in i + 1..rings.len() {
                if !holes_mutually_disjoint(rings[i], rings[j], lin_tol, radius) {
                    return None;
                }
            }
        }
    }

    let mut sheet = SheetParts::new(surface.clone(), None, face.sense, face.tolerance, tolerance);
    let face_sign = face.sense.sign();

    let emit_cut_edge = |sheet: &mut SheetParts, cut: &SplitCurve| -> EntityId {
        let vertex = sheet.vertex(cut.curve_3d.point_at(0.0));
        let edge = sheet.edge(cut.curve_3d.clone(), [vertex, vertex]);
        sheet.pcurves.insert(edge, cut.pcurve.clone());
        edge
    };

    let low_coedges = emit_existing_ring(
        body,
        face,
        surface,
        &mut sheet,
        &low_rim.coedges,
        low_rim.ring.winding * face_sign < 0.0,
        tolerance,
    )?;
    let high_coedges = emit_existing_ring(
        body,
        face,
        surface,
        &mut sheet,
        &high_rim.coedges,
        high_rim.ring.winding * face_sign > 0.0,
        tolerance,
    )?;

    let divider_edges: Vec<(EntityId, Sense)> = dividers
        .iter()
        .map(|d| {
            let edge = emit_cut_edge(&mut sheet, d.cut);
            let lower_sense = canonical_sense(d.ring.winding * face_sign > 0.0);
            (edge, lower_sense)
        })
        .collect();

    let mut work: Vec<(EntityId, Option<Point3>)> = Vec::new();

    for k in 0..band_count {
        let lower_rim = if k == 0 {
            low_coedges.clone()
        } else {
            let (edge, lower_sense) = divider_edges[k - 1];
            vec![(edge, lower_sense)]
        };
        let upper_rim = if k + 1 == band_count {
            high_coedges.clone()
        } else {
            let (edge, lower_sense) = divider_edges[k];
            vec![(edge, lower_sense.flipped())]
        };

        let mut band_loops: Vec<(Vec<(EntityId, Sense)>, bool)> =
            vec![(lower_rim, false), (upper_rim, false)];
        let mut hole_rings: Vec<&RingUv> =
            Vec::with_capacity(band_existing_holes[k].len() + band_new_disks[k].len());

        for hole in &band_existing_holes[k] {
            let coedges = emit_existing_ring(
                body,
                face,
                surface,
                &mut sheet,
                &hole.coedges,
                hole.ring.signed_area * face_sign > 0.0,
                tolerance,
            )?;
            band_loops.push((coedges, true));
            hole_rings.push(&hole.ring);
        }

        for disk in &band_new_disks[k] {
            let edge = emit_cut_edge(&mut sheet, disk.cut);
            let disk_sense = canonical_sense(disk.ring.signed_area * face_sign > 0.0);
            let disk_id = sheet.face(vec![(vec![(edge, disk_sense)], false)]);
            let disk_probe = disk_interior_probe(surface, &disk.ring, radius);
            work.push((disk_id, disk_probe));
            band_loops.push((vec![(edge, disk_sense.flipped())], true));
            hole_rings.push(&disk.ring);
        }

        let band_probe = band_interior_probe(surface, chain[k], chain[k + 1], &hole_rings, radius);
        let band_id = sheet.face(band_loops);
        work.push((band_id, band_probe));
    }

    Some((sheet.finish(), work))
}

/// Decompose a cylindrical face's loops into `(low_rim, high_rim, existing_holes)`.
///
/// Accepts both seam-free two-rim faces (single- or multi-edge rims of `Circle`, `Ellipse`, or
/// `Nurbs`) and single-loop seam-joined faces (removing the doubled axial seam bridge), together
/// with any number of zero-winding `internal` hole loops.
#[allow(clippy::too_many_arguments)]
fn extract_band(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    origin: Point3,
    axis: Vector3,
    radius: f64,
    ang_tol: f64,
    lin_tol: f64,
) -> Option<(ExistingRing, ExistingRing, Vec<ExistingRing>)> {
    let mut rims: Vec<ExistingRing> = Vec::new();
    let mut holes: Vec<ExistingRing> = Vec::new();

    for loop_ in &face.loops {
        if loop_.coedges.is_empty() {
            return None;
        }
        let chained = chain_coedges(body, &loop_.coedges);
        if loop_.internal {
            if has_repeated_edge(&chained) {
                return None;
            }
            let ring = build_existing_ring(
                body, surface, origin, axis, radius, chained, ang_tol, lin_tol,
            )?;
            if ring.ring.winding.abs() > ang_tol * 10.0
                || ring.ring.u_span() >= TAU - ang_tol
                || ring.ring.signed_area.abs() <= 1e-12
            {
                return None;
            }
            holes.push(ring);
            continue;
        }

        if let Some(sub_chains) = split_seam_joined_loop(body, &chained, axis, ang_tol) {
            for sub in sub_chains {
                let ring = build_existing_ring(
                    body, surface, origin, axis, radius, sub, ang_tol, lin_tol,
                )?;
                if (ring.ring.winding.abs() - TAU).abs() > ang_tol * 10.0 {
                    return None;
                }
                rims.push(ring);
            }
        } else {
            if has_repeated_edge(&chained) {
                return None;
            }
            let ring = build_existing_ring(
                body, surface, origin, axis, radius, chained, ang_tol, lin_tol,
            )?;
            if (ring.ring.winding.abs() - TAU).abs() > ang_tol * 10.0 {
                return None;
            }
            rims.push(ring);
        }
    }

    if rims.len() != 2 {
        return None;
    }
    let mut iter = rims.into_iter();
    let first = iter.next()?;
    let second = iter.next()?;
    if winding_rim_strictly_below(&first.ring, &second.ring, lin_tol, radius) {
        Some((first, second, holes))
    } else if winding_rim_strictly_below(&second.ring, &first.ring, lin_tol, radius) {
        Some((second, first, holes))
    } else {
        None
    }
}

fn has_repeated_edge(coedges: &[Coedge]) -> bool {
    let mut seen = BTreeSet::new();
    coedges.iter().any(|c| !seen.insert(c.edge))
}

/// If an outer loop joins two closed rims via a doubled axial seam edge (or chain of seam edges)
/// traversed once `Forward` and once `Reversed`, strip the seam bridge and return the two
/// remaining rim coedge chains.
fn split_seam_joined_loop(
    body: &Body,
    coedges: &[Coedge],
    axis: Vector3,
    ang_tol: f64,
) -> Option<[Vec<Coedge>; 2]> {
    let mut uses: BTreeMap<EntityId, Vec<Sense>> = BTreeMap::new();
    for c in coedges {
        uses.entry(c.edge).or_default().push(c.sense);
    }
    let mut seam_edges = BTreeSet::new();
    for (edge_id, senses) in &uses {
        match senses.as_slice() {
            [_] => {}
            [a, b] if a != b => {
                let edge = body.edge(*edge_id)?;
                match body.curve(edge.curve)? {
                    CurveDef::Line { direction, .. }
                        if direction.cross(axis).length() <= ang_tol * 10.0 =>
                    {
                        seam_edges.insert(*edge_id);
                    }
                    _ => return None,
                }
            }
            _ => return None,
        }
    }
    if seam_edges.is_empty() {
        return None;
    }

    let n = coedges.len();
    let first_seam = (0..n).position(|i| seam_edges.contains(&coedges[i].edge))?;
    let mut runs: Vec<Vec<Coedge>> = Vec::new();
    let mut current: Vec<Coedge> = Vec::new();
    for offset in 0..n {
        let c = &coedges[(first_seam + offset) % n];
        if seam_edges.contains(&c.edge) {
            if !current.is_empty() {
                runs.push(std::mem::take(&mut current));
            }
        } else {
            current.push(c.clone());
        }
    }
    if !current.is_empty() {
        runs.push(current);
    }
    if runs.len() != 2 {
        return None;
    }
    let mut iter = runs.into_iter();
    Some([iter.next()?, iter.next()?])
}

/// Verify a coedge chain is closed in 3D and build its unwrapped `RingUv`.
#[allow(clippy::too_many_arguments)]
fn build_existing_ring(
    body: &Body,
    surface: &SurfaceDef,
    origin: Point3,
    axis: Vector3,
    radius: f64,
    coedges: Vec<Coedge>,
    ang_tol: f64,
    lin_tol: f64,
) -> Option<ExistingRing> {
    if coedges.is_empty() {
        return None;
    }
    let mut pieces: Vec<(&CurveDef, bool)> = Vec::with_capacity(coedges.len());
    let mut first_v: Option<EntityId> = None;
    let mut prev_end_v: Option<EntityId> = None;
    let mut all_flat_circles = true;

    for c in &coedges {
        let edge = body.edge(c.edge)?;
        let curve = body.curve(edge.curve)?;
        let (sv, ev) = match c.sense {
            Sense::Forward => (edge.vertices[0], edge.vertices[1]),
            Sense::Reversed => (edge.vertices[1], edge.vertices[0]),
        };
        if let Some(prev) = prev_end_v {
            if prev != sv {
                let p_prev = body.vertex(prev)?.point;
                let p_sv = body.vertex(sv)?.point;
                if p_prev.distance(p_sv) > (lin_tol * 100.0).max(1e-6) {
                    return None;
                }
            }
        } else {
            first_v = Some(sv);
        }
        prev_end_v = Some(ev);

        match curve {
            CurveDef::Circle { normal, .. } if normal.cross(axis).length() <= ang_tol * 10.0 => {}
            CurveDef::Circle { .. } | CurveDef::Ellipse { .. } | CurveDef::Nurbs(_) => {
                all_flat_circles = false;
            }
            _ => return None,
        }
        pieces.push((curve, c.sense == Sense::Forward));
    }

    let first_v = first_v?;
    let last_v = prev_end_v?;
    if first_v != last_v {
        let p0 = body.vertex(first_v)?.point;
        let p1 = body.vertex(last_v)?.point;
        if p0.distance(p1) > (lin_tol * 100.0).max(1e-6) {
            return None;
        }
    }

    let ring = RingUv::from_chain(surface, origin, axis, radius, &pieces, ang_tol)?;
    Some(ExistingRing {
        coedges,
        ring,
        all_flat_circles,
    })
}

/// Emit an existing rim or hole coedge chain verbatim into `sheet`, optionally reversing its walk.
fn emit_existing_ring(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    sheet: &mut SheetParts,
    coedges: &[Coedge],
    flip: bool,
    tolerance: Tolerance,
) -> Option<Vec<(EntityId, Sense)>> {
    let mut out = Vec::with_capacity(coedges.len());
    let iter: Box<dyn Iterator<Item = &Coedge>> = if flip {
        Box::new(coedges.iter().rev())
    } else {
        Box::new(coedges.iter())
    };
    for coedge in iter {
        let edge = body.edge(coedge.edge)?;
        let curve = body.curve(edge.curve)?.clone();
        let p0 = body.vertex(edge.vertices[0])?.point;
        let p1 = body.vertex(edge.vertices[1])?.point;
        let sv = sheet.vertex(p0);
        let ev = if edge.vertices[0] == edge.vertices[1] {
            sv
        } else {
            sheet.vertex(p1)
        };
        let pcurve = coedge
            .pcurve
            .clone()
            .filter(|pc| pcurve::agrees(surface, &curve, pc, tolerance.linear()))
            .or_else(|| {
                pcurve::for_coedge(body, face.surface, coedge.edge)
                    .filter(|pc| pcurve::agrees(surface, &curve, pc, tolerance.linear()))
            })
            .or_else(|| sampled_pcurve(surface, &curve, tolerance))?;
        let edge_id = sheet.edge(curve, [sv, ev]);
        sheet.pcurves.insert(edge_id, pcurve);
        let sense = if flip {
            coedge.sense.flipped()
        } else {
            coedge.sense
        };
        out.push((edge_id, sense));
    }
    Some(out)
}
