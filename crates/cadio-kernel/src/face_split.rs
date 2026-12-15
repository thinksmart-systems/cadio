//! Splitting one face along exact curves in its own parameter plane.
//!
//! A face is a region of a surface: its loops bound the material, and what a cut does to it is a
//! question about the face's **parameters**, not about space. A line that crosses a plane and a
//! latitude that crosses a cylinder are the same operation there — two curves meeting at a point of
//! a two-dimensional chart — so the work is done once, in `(u, v)`, and the answer is lifted back
//! onto the surface through the curves themselves.
//!
//! The steps are the classical ones, each checkable on its own:
//!
//! * **Unwrap the chart.** A surface that closes on itself states its period, and every rim is
//!   moved by whole periods until it stands beside its neighbours, so a cylinder's or a sphere's
//!   loops and cuts live in one window instead of wrapping mid-curve (docs/adr/0037).
//! * **Imprint.** Every cut is crossed against every rim and against the other cuts, by adaptive
//!   sampling, a bounding-volume broad phase, exact orientation predicates and a two-dimensional
//!   Newton walk. The parameters found are the exact places the curves meet.
//! * **Split the curves there.** A rim and a cut are cut at those parameters into pieces, each with
//!   its own curve in space and in the chart, so the two statements of every piece agree.
//! * **Arrange and extract.** The pieces form a half-edge arrangement in the chart; minimal cycles
//!   are traced, the cycles inside the original trimmed region are kept, and the ones that bound
//!   material become faces while the ones that bound holes become `Loop::internal` loops.
//!
//! The result is a [`BodyKind::Sheet`]: one face became several that share every imprinted edge,
//! one use each way, and nothing else about the body changes. Splitting is therefore a step that
//! changes no volume, which is what makes it checkable on its own.

use std::collections::BTreeMap;
use std::fmt;

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    NurbsCurve, NurbsCurve2, PCurve, Point2, Point3, Sense, Shell, SurfaceDef, SurfaceRef,
    Tolerance, TopologyJournal, Vertex,
};

use crate::nurbs_ops;
use crate::pcurve;
use crate::spatial::{Aabb3, Bvh, orient2d};
use crate::ssi::SsiBranch;
use crate::surface_eval::SurfaceEval;

/// How many stated tolerances apart two chart points may stand and still be one node.
///
/// An imprint is found once through a rim and once through another cut, and the two walks land on
/// the same point to within their own convergence. Everything below this is one vertex; everything
/// above is a real gap that the arrangement must keep.
const NODE_MERGE: f64 = 100.0;

/// One curve a face is cut along, stated in space and in the face's parameter plane.
///
/// Both statements run the same way — `t: 0 -> 1` names one end of the cut in space and the same
/// end in the chart — which is the contract a coedge already keeps (docs/adr/0037).
#[derive(Debug, Clone, PartialEq)]
pub struct SplitCurve {
    pub curve_3d: CurveDef,
    pub pcurve: PCurve,
    /// Whether the cut closes on itself: an island punched out of the face's interior.
    pub closed: bool,
}

impl SplitCurve {
    pub fn new(curve_3d: CurveDef, pcurve: PCurve, closed: bool) -> Self {
        Self {
            curve_3d,
            pcurve,
            closed,
        }
    }

    /// The cut a surface–surface intersection states on the **first** surface's patch.
    pub fn from_ssi_a(branch: &SsiBranch) -> Self {
        Self {
            curve_3d: CurveDef::Nurbs(branch.curve_3d.clone()),
            pcurve: branch.pcurve_a.clone(),
            closed: branch.closed,
        }
    }

    /// The cut the same intersection states on the **second** surface's patch.
    pub fn from_ssi_b(branch: &SsiBranch) -> Self {
        Self {
            curve_3d: CurveDef::Nurbs(branch.curve_3d.clone()),
            pcurve: branch.pcurve_b.clone(),
            closed: branch.closed,
        }
    }
}

/// What splitting a face produced: the sheet of sub-faces, their identities, and the lineage.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceSplitResult {
    /// The sub-faces as one open sheet: every imprinted edge is shared, and the original rims are
    /// the sheet's free boundary.
    pub sheet: Body,
    /// The sub-faces, in the sheet's own order.
    pub face_ids: Vec<EntityId>,
    /// What happened to the identities: the builder's creation order and the face's split.
    pub journal: TopologyJournal,
}

/// Why a face could not be split.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FaceSplitError {
    /// The tolerance is not a positive finite distance in its linear or angular part.
    InvalidTolerance,
    /// The body has no face with that identity.
    FaceNotFound { face: EntityId },
    /// The face states no parameter domain and its boundary bounds no chart, so there is no plane
    /// for the imprint to be a curve in.
    MissingDomain { face: EntityId },
    /// A rim of the face states no pcurve, and this build cannot state one for its curve, so the
    /// rim has no image for the cut to cross.
    MissingPCurve { edge: EntityId },
    /// A stated cut does not lie on the face's own surface: its curve in space and its curve in
    /// the chart name different points.
    SplitCurveOffSurface { index: usize },
    /// A cut collapses when it is cut at its own imprint parameters.
    DegenerateSplit(&'static str),
    /// The cuts divide the face into fewer than two pieces, so nothing was split.
    NoOpSplit,
    /// The result broke a structural rule the kernel promises: the named check is the one that
    /// failed.
    Topology(&'static str),
}

impl fmt::Display for FaceSplitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FaceSplitError::InvalidTolerance => {
                write!(formatter, "the tolerance is not a positive finite distance")
            }
            FaceSplitError::FaceNotFound { face } => {
                write!(formatter, "the body has no face {face}")
            }
            FaceSplitError::MissingDomain { face } => write!(
                formatter,
                "face {face} states no parameter domain and its boundary bounds no chart"
            ),
            FaceSplitError::MissingPCurve { edge } => write!(
                formatter,
                "edge {edge} has no pcurve on the face's surface, so it has no image to cut"
            ),
            FaceSplitError::SplitCurveOffSurface { index } => write!(
                formatter,
                "split curve {index} is not on the face's surface: its curve and its pcurve disagree"
            ),
            FaceSplitError::DegenerateSplit(what) => write!(formatter, "degenerate split: {what}"),
            FaceSplitError::NoOpSplit => {
                write!(formatter, "the cuts do not divide the face")
            }
            FaceSplitError::Topology(check) => {
                write!(formatter, "the split sheet fails the {check} check")
            }
        }
    }
}

impl std::error::Error for FaceSplitError {}

/// Split one face along `splits`, in the face's own parameter plane.
///
/// Every piece keeps the face's surface and sense; the sub-faces share one vertex and one edge per
/// imprinted interface, and their tolerances keep the order `tol(vertex) ≥ tol(edge) ≥ tol(face)`.
/// `tolerance` is the grading of this operation: it is the pcurve agreement, the merge distance of
/// the imprint and the tolerance every new entity carries.
pub fn split_face(
    body: &Body,
    face_id: EntityId,
    splits: &[SplitCurve],
    tolerance: Tolerance,
) -> Result<FaceSplitResult, FaceSplitError> {
    if !(tolerance.linear.is_finite()
        && tolerance.linear > 0.0
        && tolerance.angular.is_finite()
        && tolerance.angular > 0.0)
    {
        return Err(FaceSplitError::InvalidTolerance);
    }
    if splits.is_empty() {
        return Err(FaceSplitError::NoOpSplit);
    }
    let (shell_index, face_index) = locate_face(body, face_id)?;
    let face = body.shells[shell_index].faces[face_index].clone();
    let Some(surface) = body.surface(face.surface) else {
        return Err(FaceSplitError::Topology("a face that names no surface"));
    };
    let mut chart = Chart::new(surface, tolerance, face.domain);

    let (mut boundary, loops) = boundary_sources(body, &face, surface, &chart, tolerance)?;
    // A face that states the box it is the whole of — a torus, a surface of revolution, a whole
    // patch — has a chart whose window is that box: its loops are the seam it closes through, not
    // a rim that bounds it. The box bounds the region then, and the rim's own extent bounds it
    // otherwise.
    let stated = face
        .domain
        .filter(|domain| domain.u1 > domain.u0 && domain.v1 > domain.v0)
        .map(|domain| (domain.u0, domain.u1, domain.v0, domain.v1));
    let bounded =
        |extent: &(f64, f64, f64, f64)| extent.1 > extent.0 + 1e-12 && extent.3 > extent.2 + 1e-12;
    let (u_lo, u_hi, v_lo, v_hi) = stated
        .or_else(|| chart_extent(&boundary, &chart).filter(bounded))
        .ok_or(FaceSplitError::MissingDomain { face: face_id })?;
    chart.window = (u_lo, u_hi, v_lo, v_hi);
    // Every curve is brought into that window: a rim or a cut stated a whole turn away is the same
    // curve, and the arrangement can only meet the curves it holds in one chart.
    for source in boundary.iter_mut() {
        shift_into_window(&mut source.pcurve, &chart);
    }
    let mut region = region_polygons(&boundary, &loops, &chart);
    let mut chart_area = region_area(&region);
    if chart_area.abs() <= chart.area_epsilon()
        && let Some((u0, u1, v0, v1)) = stated
    {
        region = vec![vec![
            Point2::new(u0, v0),
            Point2::new(u1, v0),
            Point2::new(u1, v1),
            Point2::new(u0, v1),
        ]];
        chart_area = region_area(&region);
    }
    if chart_area.abs() <= chart.area_epsilon() {
        return Err(FaceSplitError::MissingDomain { face: face_id });
    }
    // A face whose loops run clockwise in the chart is the same surface seen from its other side —
    // a reversed cap, a bore's wall — and its pieces have to keep that statement, so every loop
    // built here is emitted the way round the face stated it.
    let turned = chart_area < 0.0;

    let mut cuts = cut_sources(splits, surface, &chart, tolerance)?;
    imprint(&mut cuts, &mut boundary, &chart);

    let mut nodes = Nodes::default();
    let mut arcs = Vec::new();
    for source in boundary.iter().chain(cuts.iter()) {
        append_arcs(source, &chart, &mut nodes, &mut arcs)?;
    }

    let cycles = trace(&arcs, nodes.points.len());
    let polygons: Vec<Vec<Point2>> = cycles
        .iter()
        .map(|cycle| cycle_polygon(cycle, &arcs, &chart))
        .collect();
    // Each cycle's own box, so a probe is only crossed against the outlines that can reach it.
    let outlines: Vec<Outline> = polygons
        .iter()
        .map(|polygon| Outline::of(polygon.clone()))
        .collect();
    let geometry: Vec<CycleGeometry> = cycles
        .iter()
        .enumerate()
        .map(|(cycle_index, cycle)| {
            let polygon = polygons[cycle_index].clone();
            let area = signed_area(&polygon);
            let representative =
                cycle_representative(cycle_index, cycle, &outlines, area, &arcs, &region, &chart);
            CycleGeometry {
                area,
                representative,
                polygon,
                inside: point_in_region(representative, &region, &chart),
            }
        })
        .collect();
    let epsilon = chart.area_epsilon();
    let faces: Vec<usize> = (0..cycles.len())
        .filter(|index| geometry[*index].area > epsilon && geometry[*index].inside)
        .collect();
    let holes: Vec<usize> = (0..cycles.len())
        .filter(|index| geometry[*index].area < -epsilon && geometry[*index].inside)
        .collect();
    if faces.len() < 2 {
        return Err(FaceSplitError::NoOpSplit);
    }
    // A hole belongs to the smallest face that holds it: the immediate parent, not an ancestor
    // whose own hole it sits inside.
    let mut assigned: Vec<Vec<usize>> = vec![Vec::new(); faces.len()];
    for hole in holes {
        let point = geometry[hole].representative;
        let mut parent: Option<(f64, usize)> = None;
        for (slot, cycle) in faces.iter().enumerate() {
            if !inside_polygon(point, &geometry[*cycle].polygon, &chart) {
                continue;
            }
            let area = geometry[*cycle].area;
            if parent.is_none_or(|(best, _)| area < best) {
                parent = Some((area, slot));
            }
        }
        if let Some((_, slot)) = parent {
            assigned[slot].push(hole);
        }
    }

    assemble(
        &face, surface, &cycles, &faces, &assigned, &arcs, &nodes, turned, face_id, tolerance,
    )
}

/// The shell and face position of an identity, or the refusal that it is not there.
fn locate_face(body: &Body, face: EntityId) -> Result<(usize, usize), FaceSplitError> {
    for (shell, shell_) in body.shells.iter().enumerate() {
        if let Some(index) = shell_.faces.iter().position(|face_| face_.id == face) {
            return Ok((shell, index));
        }
    }
    Err(FaceSplitError::FaceNotFound { face })
}

// ---------------------------------------------------------------------------------------------
// The chart
// ---------------------------------------------------------------------------------------------

/// A surface read as a two-dimensional chart: its periods, the tolerance each axis carries, and the
/// window its boundary occupies.
///
/// The tolerances are the surface's own metric rather than a number in parameter units: a
/// cylinder's `u` is an angle, so a stated linear tolerance is that many radians times the radius.
/// Two points are compared in units of those tolerances, which is what makes a comparison mean the
/// same thing on a plane, a cylinder and a patch.
struct Chart {
    period: (Option<f64>, Option<f64>),
    u_tol: f64,
    v_tol: f64,
    window: (f64, f64, f64, f64),
}

impl Chart {
    fn new(surface: &SurfaceDef, tolerance: Tolerance, domain: Option<Domain>) -> Self {
        let (u0, u1, v0, v1) = match domain {
            Some(domain) => (domain.u0, domain.u1, domain.v0, domain.v1),
            None => (0.0, 1.0, 0.0, 1.0),
        };
        let (mut along_u, mut along_v) = (0.0_f64, 0.0_f64);
        for row in 0..=2 {
            for column in 0..=2 {
                let u = u0 + (u1 - u0) * row as f64 / 2.0;
                let v = v0 + (v1 - v0) * column as f64 / 2.0;
                let sample = surface.eval(u, v);
                along_u = along_u.max(sample.du.length());
                along_v = along_v.max(sample.dv.length());
            }
        }
        let metric = |value: f64| {
            if value.is_finite() && value > 0.0 {
                value
            } else {
                1.0
            }
        };
        Self {
            period: surface.period(),
            u_tol: tolerance.linear / metric(along_u),
            v_tol: tolerance.linear / metric(along_v),
            window: (u0, u1, v0, v1),
        }
    }

    /// The distance between two chart points, in units of the stated tolerance.
    fn apart(&self, one: Point2, other: Point2) -> f64 {
        let du = self.wrapped(self.period.0, one.x - other.x);
        let dv = self.wrapped(self.period.1, one.y - other.y);
        ((du / self.u_tol).powi(2) + (dv / self.v_tol).powi(2)).sqrt()
    }

    /// A periodic difference folded to the representative nearest zero: two parameters a whole
    /// period apart name the same point of the surface.
    fn wrapped(&self, period: Option<f64>, delta: f64) -> f64 {
        match period {
            Some(period) if period > 0.0 => {
                let mut folded = delta.rem_euclid(period);
                if folded > period * 0.5 {
                    folded -= period;
                }
                folded
            }
            _ => delta,
        }
    }

    /// The same parameter moved by whole periods to stand nearest `near`.
    fn continued(&self, period: Option<f64>, value: f64, near: f64) -> f64 {
        match period {
            Some(period) if period > 0.0 => value + ((near - value) / period).round() * period,
            _ => value,
        }
    }

    /// The whole turns a stated cut may be off by, so a probe is tried in each.
    fn turns(&self) -> Vec<(f64, f64)> {
        let u_turns = match self.period.0 {
            Some(period) if period > 0.0 => vec![0.0, -period, period],
            _ => vec![0.0],
        };
        let v_turns = match self.period.1 {
            Some(period) if period > 0.0 => vec![0.0, -period, period],
            _ => vec![0.0],
        };
        let mut out = Vec::with_capacity(u_turns.len() * v_turns.len());
        for &du in &u_turns {
            for &dv in &v_turns {
                out.push((du, dv));
            }
        }
        out
    }

    /// Cycles smaller than this bound no area: a dangling chain walked out and back, or a sliver
    /// below the model's own resolution.
    fn area_epsilon(&self) -> f64 {
        let width = (self.window.1 - self.window.0).abs();
        let height = (self.window.3 - self.window.2).abs();
        width.max(height).powi(2) * 1e-9
    }
}

/// The window the face's boundary occupies, or `None` when it does not occupy one.
fn chart_extent(boundary: &[Source], chart: &Chart) -> Option<(f64, f64, f64, f64)> {
    let mut low = Point2::new(f64::INFINITY, f64::INFINITY);
    let mut high = Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
    for source in boundary {
        for (_, point) in samples(&source.pcurve, chart) {
            low.x = low.x.min(point.x);
            low.y = low.y.min(point.y);
            high.x = high.x.max(point.x);
            high.y = high.y.max(point.y);
        }
    }
    let finite = [low.x, low.y, high.x, high.y]
        .iter()
        .all(|value| value.is_finite());
    finite.then_some((low.x, high.x, low.y, high.y))
}

// ---------------------------------------------------------------------------------------------
// The material's own curves
// ---------------------------------------------------------------------------------------------

/// One curve a face's boundary or a cut contributes, before it is cut at its imprint parameters.
struct Source {
    curve: CurveDef,
    pcurve: PCurve,
    closed: bool,
    /// Whether the loop walks this curve forwards. Only a boundary source states it; a cut is read
    /// in its own direction and the arrangement supplies the rest.
    forward: bool,
    params: Vec<f64>,
}

/// The face's rims as chart curves, unwrapped so that each loop is one continuous run, and the
/// member positions of each loop.
fn boundary_sources(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    chart: &Chart,
    tolerance: Tolerance,
) -> Result<(Vec<Source>, Vec<Vec<usize>>), FaceSplitError> {
    let mut sources: Vec<Source> = Vec::new();
    let mut loops: Vec<Vec<usize>> = Vec::new();
    for loop_ in &face.loops {
        let mut members = Vec::new();
        let mut previous: Option<Point2> = None;
        for coedge in &loop_.coedges {
            let edge = body
                .edge(coedge.edge)
                .ok_or(FaceSplitError::Topology("a coedge that names no edge"))?;
            let curve = body
                .curve(edge.curve)
                .ok_or(FaceSplitError::Topology("an edge that names no curve"))?
                .clone();
            let stated = match &coedge.pcurve {
                Some(pcurve) => pcurve.clone(),
                None => pcurve::for_coedge(body, face.surface, coedge.edge)
                    .or_else(|| invert_curve_pcurve(surface, &curve, face.domain, chart, tolerance))
                    .ok_or(FaceSplitError::MissingPCurve { edge: coedge.edge })?,
            };
            let forward = coedge.sense == Sense::Forward;
            let mut pcurve = stated;
            // The rim a loop states is continuous along the loop, or the chart a cut is crossed
            // against would jump a period in the middle of a loop.
            if let Some(last) = previous {
                let at = if forward {
                    pcurve.point_at(0.0)
                } else {
                    pcurve.point_at(1.0)
                };
                if let Some(period) = chart.period.0 {
                    let turn = ((last.x - at.x) / period).round();
                    if turn != 0.0 {
                        pcurve = shift_u(&pcurve, turn * period);
                    }
                }
                if let Some(period) = chart.period.1 {
                    let turn = ((last.y - at.y) / period).round();
                    if turn != 0.0 {
                        pcurve = shift_v(&pcurve, turn * period);
                    }
                }
            }
            let leaving = if forward {
                pcurve.point_at(1.0)
            } else {
                pcurve.point_at(0.0)
            };
            previous = Some(leaving);
            let closed = curve.is_closed();
            members.push(sources.len());
            sources.push(Source {
                curve,
                pcurve,
                closed,
                forward,
                params: Vec::new(),
            });
        }
        if members.is_empty() {
            return Err(FaceSplitError::MissingDomain { face: face.id });
        }
        loops.push(members);
    }
    Ok((sources, loops))
}

/// The cuts, verified on the surface, split across periodic seams, and moved into the chart's window.
fn cut_sources(
    splits: &[SplitCurve],
    surface: &SurfaceDef,
    chart: &Chart,
    tolerance: Tolerance,
) -> Result<Vec<Source>, FaceSplitError> {
    let mut sources = Vec::with_capacity(splits.len());
    for (index, split) in splits.iter().enumerate() {
        if !pcurve::agrees(surface, &split.curve_3d, &split.pcurve, tolerance.linear) {
            return Err(FaceSplitError::SplitCurveOffSurface { index });
        }
        let crossings = seam_crossings(&split.pcurve, chart);
        if crossings.is_empty() {
            let mut pcurve = split.pcurve.clone();
            shift_into_window(&mut pcurve, chart);
            sources.push(Source {
                curve: split.curve_3d.clone(),
                pcurve,
                closed: split.closed,
                forward: true,
                params: Vec::new(),
            });
        } else {
            let mut params = Vec::with_capacity(crossings.len() + 2);
            params.push(0.0);
            params.extend(crossings);
            params.push(1.0);
            for pair in params.windows(2) {
                let (from, to) = (pair[0], pair[1]);
                if to - from <= 1e-9 {
                    continue;
                }
                let mut pcurve = sub_pcurve(&split.pcurve, from, to)?;
                let curve = sub_curve(&split.curve_3d, from, to)?;
                shift_into_window(&mut pcurve, chart);
                sources.push(Source {
                    curve,
                    pcurve,
                    closed: false,
                    forward: true,
                    params: Vec::new(),
                });
            }
        }
    }
    Ok(sources)
}

/// Interior parameters in `(0, 1)` where `pcurve` crosses any periodic seam `u_lo + k * period_u`
/// or `v_lo + k * period_v`.
fn seam_crossings(pcurve: &PCurve, chart: &Chart) -> Vec<f64> {
    let mut crossings = Vec::new();
    if chart.period.0.is_none() && chart.period.1.is_none() {
        return crossings;
    }
    let sampled = samples(pcurve, chart);
    if sampled.len() < 2 {
        return crossings;
    }
    let mut collect_axis = |period: f64, base: f64, coord: fn(Point2) -> f64| {
        if !(period.is_finite() && period > 0.0) {
            return;
        }
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for (_, pt) in &sampled {
            let c = coord(*pt);
            lo = lo.min(c);
            hi = hi.max(c);
        }
        let k_min = ((lo - base) / period).floor() as i64 - 1;
        let k_max = ((hi - base) / period).ceil() as i64 + 1;
        for k in k_min..=k_max {
            let seam = base + (k as f64) * period;
            for (idx, &(t, pt)) in sampled.iter().enumerate() {
                if idx == 0 || idx + 1 == sampled.len() {
                    continue;
                }
                let d = coord(pt) - seam;
                if d.abs() <= 1e-12 && t > 1e-9 && t < 1.0 - 1e-9 {
                    let prev_sign = sampled[..idx]
                        .iter()
                        .rev()
                        .map(|(_, p)| coord(*p) - seam)
                        .find(|v| v.abs() > 1e-12);
                    let next_sign = sampled[idx + 1..]
                        .iter()
                        .map(|(_, p)| coord(*p) - seam)
                        .find(|v| v.abs() > 1e-12);
                    if let (Some(p), Some(n)) = (prev_sign, next_sign)
                        && ((p < 0.0 && n > 0.0) || (p > 0.0 && n < 0.0))
                    {
                        crossings.push(t);
                    }
                }
            }
            for pair in sampled.windows(2) {
                let (t0, p0) = pair[0];
                let (t1, p1) = pair[1];
                let d0 = coord(p0) - seam;
                let d1 = coord(p1) - seam;
                if (d0 < 0.0 && d1 > 0.0) || (d0 > 0.0 && d1 < 0.0) {
                    let mut a = t0;
                    let mut b = t1;
                    let mut fa = d0;
                    for _ in 0..52 {
                        let mid = 0.5 * (a + b);
                        let fm = coord(pcurve.point_at(mid)) - seam;
                        if fm == 0.0 {
                            a = mid;
                            b = mid;
                            break;
                        }
                        if (fa < 0.0 && fm < 0.0) || (fa > 0.0 && fm > 0.0) {
                            a = mid;
                            fa = fm;
                        } else {
                            b = mid;
                        }
                    }
                    let t = 0.5 * (a + b);
                    if t > 1e-9 && t < 1.0 - 1e-9 {
                        crossings.push(t);
                    }
                }
            }
        }
    };
    if let Some(period_u) = chart.period.0 {
        collect_axis(period_u, chart.window.0, |p| p.x);
    }
    if let Some(period_v) = chart.period.1 {
        collect_axis(period_v, chart.window.2, |p| p.y);
    }
    crossings.sort_by(f64::total_cmp);
    crossings.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);
    crossings
}

/// The same curve stated inside the window: a rim or a cut a whole turn away is the same curve.
fn shift_into_window(pcurve: &mut PCurve, chart: &Chart) {
    let centre = curve_centre(pcurve, chart);
    if let Some(period) = chart.period.0 {
        let middle = (chart.window.0 + chart.window.1) * 0.5;
        let turn = ((middle - centre.x) / period).round();
        if turn != 0.0 {
            *pcurve = shift_u(pcurve, turn * period);
        }
    }
    if let Some(period) = chart.period.1 {
        let middle = (chart.window.2 + chart.window.3) * 0.5;
        let turn = ((middle - centre.y) / period).round();
        if turn != 0.0 {
            *pcurve = shift_v(pcurve, turn * period);
        }
    }
}

/// The middle of a curve's own chart extent.
fn curve_centre(pcurve: &PCurve, chart: &Chart) -> Point2 {
    let points = samples(pcurve, chart);
    let mut low = points[0].1;
    let mut high = points[0].1;
    for (_, point) in &points {
        low.x = low.x.min(point.x);
        low.y = low.y.min(point.y);
        high.x = high.x.max(point.x);
        high.y = high.y.max(point.y);
    }
    Point2::new((low.x + high.x) * 0.5, (low.y + high.y) * 0.5)
}

// ---------------------------------------------------------------------------------------------
// Imprinting
// ---------------------------------------------------------------------------------------------

/// Cross every cut with every rim and with every other cut, recording each parameter found on both
/// sides of the meeting.
fn imprint(cuts: &mut [Source], boundary: &mut [Source], chart: &Chart) {
    let mut hits: Vec<(bool, usize, f64)> = Vec::new();
    for (cut, source) in cuts.iter().enumerate() {
        for (rim, rim_source) in boundary.iter().enumerate() {
            for (at_cut, at_rim) in intersections(&source.pcurve, &rim_source.pcurve, chart) {
                hits.push((true, cut, at_cut));
                hits.push((false, rim, at_rim));
            }
        }
    }
    for one in 0..cuts.len() {
        for other in one + 1..cuts.len() {
            for (at_one, at_other) in intersections(&cuts[one].pcurve, &cuts[other].pcurve, chart) {
                hits.push((true, one, at_one));
                hits.push((true, other, at_other));
            }
        }
    }
    // A cut that **ends** on a rim is an incidence too. The crossing test states where two curves
    // cross, and a cut that stops on the boundary touches it without crossing it — which is the
    // ordinary shape of a cut clipped to the piece of chart a face states.
    for (cut, source) in cuts.iter().enumerate() {
        for end in [0.0, 1.0] {
            let at = source.pcurve.point_at(end);
            for (rim, rim_source) in boundary.iter().enumerate() {
                let Some(param) = nearest_parameter(&rim_source.pcurve, at, chart) else {
                    continue;
                };
                if chart.apart(rim_source.pcurve.point_at(param), at) > NODE_MERGE {
                    continue;
                }
                hits.push((true, cut, end));
                hits.push((false, rim, param));
            }
        }
    }
    // The same the other way round: a rim that ends in the middle of a cut is an incidence too, and
    // it is the ordinary shape of a rim clipped to the piece of chart the cut divides.
    for (rim, rim_source) in boundary.iter().enumerate() {
        for end in [0.0, 1.0] {
            let at = rim_source.pcurve.point_at(end);
            for (cut, source) in cuts.iter().enumerate() {
                let Some(param) = nearest_parameter(&source.pcurve, at, chart) else {
                    continue;
                };
                if chart.apart(source.pcurve.point_at(param), at) > NODE_MERGE {
                    continue;
                }
                hits.push((true, cut, param));
                hits.push((false, rim, end));
            }
        }
    }
    // The same for one cut meeting another: a cut that is the piece of a longer crossing, clipped
    // to the chart, ends on the next piece rather than crossing it.
    for one in 0..cuts.len() {
        for other in 0..cuts.len() {
            if one == other {
                continue;
            }
            for end in [0.0, 1.0] {
                let at = cuts[one].pcurve.point_at(end);
                let Some(param) = nearest_parameter(&cuts[other].pcurve, at, chart) else {
                    continue;
                };
                if chart.apart(cuts[other].pcurve.point_at(param), at) > NODE_MERGE {
                    continue;
                }
                hits.push((true, one, end));
                hits.push((true, other, param));
            }
        }
    }
    for (is_cut, index, param) in hits {
        if !(param.is_finite() && (-1e-9..=1.0 + 1e-9).contains(&param)) {
            continue;
        }
        let param = param.clamp(0.0, 1.0);
        if is_cut {
            cuts[index].params.push(param);
        } else {
            boundary[index].params.push(param);
        }
    }
}

/// Every parameter pair at which two chart curves meet.
fn intersections(one: &PCurve, other: &PCurve, chart: &Chart) -> Vec<(f64, f64)> {
    let left = samples(one, chart);
    let right = samples(other, chart);
    if left.len() < 2 || right.len() < 2 {
        return Vec::new();
    }
    let left_boxes: Vec<(usize, Aabb3)> = (0..left.len() - 1)
        .map(|index| (index, segment_box(left[index].1, left[index + 1].1)))
        .collect();
    let right_boxes: Vec<(usize, Aabb3)> = (0..right.len() - 1)
        .map(|index| (index, segment_box(right[index].1, right[index + 1].1)))
        .collect();
    let pairs = Bvh::build(&left_boxes).overlap_pairs(&Bvh::build(&right_boxes));
    let mut found: Vec<(f64, f64)> = Vec::new();
    for (first, second) in pairs {
        let (from, to) = (left[first].0, left[first + 1].0);
        let (start, end) = (right[second].0, right[second + 1].0);
        let (p, q) = (left[first].1, left[first + 1].1);
        let (r, s) = (right[second].1, right[second + 1].1);
        if !segments_touch(p, q, r, s, chart) {
            continue;
        }
        let Some((along, along_other)) = segment_parameters(p, q, r, s) else {
            continue;
        };
        let seed = (
            from + (to - from) * along,
            start + (end - start) * along_other,
        );
        if let Some(meeting) = refine(one, other, seed, chart)
            && crossing(one, other, meeting, chart)
        {
            found.push(meeting);
        }
    }
    found.sort_by(|left, right| left.0.total_cmp(&right.0).then(left.1.total_cmp(&right.1)));
    found.dedup_by(|left, right| {
        (left.0 - right.0).abs() <= 1e-9 && (left.1 - right.1).abs() <= 1e-9
    });
    found
}

/// Whether two curves cross at `meeting` rather than running along each other.
///
/// Two curves that share a locus meet at every point of the stretch they share, and the sampler
/// hands that pair to the exact predicates at each of its own steps: one cylinder standing on a
/// plate gave 511 imprinted nodes where there were two real ones, which is what made the partition
/// crawl. A meeting is an imprint node only when the curves stand apart just either side of it.
///
/// The curves are compared by *distance*, not by their parameters: a stretch can be walked the
/// opposite way or at a different speed and still be one locus, and stepping both curves by the
/// same amount would then call it a crossing.
fn crossing(one: &PCurve, other: &PCurve, meeting: (f64, f64), chart: &Chart) -> bool {
    const STEP: f64 = 1e-3;
    let (at, _) = meeting;
    let mut off_stretch = 0usize;
    for toward in [-STEP, STEP] {
        let here = one.point_at((at + toward).clamp(0.0, 1.0));
        let apart = nearest_parameter(other, here, chart)
            .is_none_or(|param| chart.apart(other.point_at(param), here) > NODE_MERGE);
        if apart {
            off_stretch += 1;
        }
    }
    // One side is enough when the meeting sits at a curve's own end: a rim stops on a cut there.
    let at_end = at <= STEP || at >= 1.0 - STEP;
    off_stretch == 2 || (at_end && off_stretch == 1)
}

fn segment_box(from: Point2, to: Point2) -> Aabb3 {
    Aabb3::new(
        Point3::new(from.x.min(to.x), from.y.min(to.y), 0.0),
        Point3::new(from.x.max(to.x), from.y.max(to.y), 0.0),
    )
}

/// Whether two chart segments meet: a proper crossing, or an end that lands on the other segment
/// within the chart's own tolerance.
///
/// The exact orientations decide a crossing. They cannot decide a *touch*: a cut whose end is the
/// same point of the rim as one of the rim's own polyline samples has that end a few ulps off the
/// sample, and the four orientations then all carry one sign — the meeting exists, the sign test
/// does not see it. The end is therefore also measured against the other segment, in units of the
/// stated tolerance, and the Newton walk decides afterwards whether the two curves really meet.
fn segments_touch(p: Point2, q: Point2, r: Point2, s: Point2, chart: &Chart) -> bool {
    let first = orient2d(r, s, p);
    let second = orient2d(r, s, q);
    let third = orient2d(p, q, r);
    let fourth = orient2d(p, q, s);
    if ![first, second, third, fourth]
        .iter()
        .all(|value| value.is_finite())
    {
        return false;
    }
    if first * second <= 0.0 && third * fourth <= 0.0 {
        return true;
    }
    let near = |point: Point2, from: Point2, to: Point2| {
        chart.apart(point, nearest_on_segment(point, from, to)) <= NODE_MERGE
    };
    near(p, r, s) || near(q, r, s) || near(r, p, q) || near(s, p, q)
}

/// The point of a segment nearest `point`.
fn nearest_on_segment(point: Point2, from: Point2, to: Point2) -> Point2 {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let length = dx * dx + dy * dy;
    if !(length.is_finite() && length > 0.0) {
        return from;
    }
    let along = (((point.x - from.x) * dx + (point.y - from.y) * dy) / length).clamp(0.0, 1.0);
    Point2::new(from.x + dx * along, from.y + dy * along)
}

/// The parameters of the segment intersection inside each segment, clamped into it.
fn segment_parameters(p: Point2, q: Point2, r: Point2, s: Point2) -> Option<(f64, f64)> {
    let along = (q.x - p.x, q.y - p.y);
    let across = (s.x - r.x, s.y - r.y);
    let determinant = along.0 * across.1 - along.1 * across.0;
    if !determinant.is_finite() || determinant.abs() <= f64::MIN_POSITIVE {
        return None;
    }
    let offset = (r.x - p.x, r.y - p.y);
    let one = (offset.0 * across.1 - offset.1 * across.0) / determinant;
    let other = (offset.0 * along.1 - offset.1 * along.0) / determinant;
    if !one.is_finite() || !other.is_finite() {
        return None;
    }
    Some((one.clamp(0.0, 1.0), other.clamp(0.0, 1.0)))
}

/// The nearest exact meeting of two chart curves to a seed, by damped two-dimensional Newton on
/// `A(t) = B(s)`, accepted only where the two curves agree to within ten tolerances.
fn refine(one: &PCurve, other: &PCurve, seed: (f64, f64), chart: &Chart) -> Option<(f64, f64)> {
    let (mut at, mut other_at) = (seed.0.clamp(0.0, 1.0), seed.1.clamp(0.0, 1.0));
    let mut best = (f64::INFINITY, at, other_at);
    for _ in 0..24 {
        let left = one.point_at(at);
        let right = other.point_at(other_at);
        // The residual is measured on the surface, so a periodic parameter is folded by its period
        // exactly as `apart` folds it: a longitude a whole turn away is the same point, not a gap.
        let residual = (
            chart.wrapped(chart.period.0, left.x - right.x),
            chart.wrapped(chart.period.1, left.y - right.y),
        );
        let measure = chart.apart(left, right);
        if measure < best.0 {
            best = (measure, at, other_at);
        }
        if measure <= 1e-3 {
            break;
        }
        let along = tangent(one, at);
        let across = tangent(other, other_at);
        let determinant = along.0 * across.1 - across.0 * along.1;
        if !determinant.is_finite() || determinant.abs() <= f64::MIN_POSITIVE {
            break;
        }
        // A'(t)·dt − B'(s)·ds = −residual, so the right-hand side carries one minus and Cramer's
        // rule puts it on the first unknown's numerator: dropping it walks the wrong way along the
        // first curve and only damping hides that.
        let mut step = (
            -(residual.0 * across.1 - across.0 * residual.1) / determinant,
            (along.0 * residual.1 - residual.0 * along.1) / determinant,
        );
        if !step.0.is_finite() || !step.1.is_finite() {
            break;
        }
        let reach = step.0.abs().max(step.1.abs());
        if reach > 0.25 {
            step.0 *= 0.25 / reach;
            step.1 *= 0.25 / reach;
        }
        let mut accepted = false;
        for _ in 0..8 {
            let next = (
                (at + step.0).clamp(0.0, 1.0),
                (other_at + step.1).clamp(0.0, 1.0),
            );
            let next_measure = chart.apart(one.point_at(next.0), other.point_at(next.1));
            if next_measure < measure {
                at = next.0;
                other_at = next.1;
                accepted = true;
                break;
            }
            step.0 *= 0.5;
            step.1 *= 0.5;
        }
        if !accepted {
            break;
        }
    }
    (best.0 <= 10.0).then_some((best.1, best.2))
}

/// The curve's direction at `t`, by a central difference kept inside its domain.
fn tangent(curve: &PCurve, t: f64) -> (f64, f64) {
    let step = 1e-6;
    let low = (t - step).max(0.0);
    let high = (t + step).min(1.0);
    let span = high - low;
    if span <= 0.0 {
        return (0.0, 0.0);
    }
    let one = curve.point_at(low);
    let other = curve.point_at(high);
    ((other.x - one.x) / span, (other.y - one.y) / span)
}

/// A curve's polyline, subdivided until each chord stands within a few tolerances of the curve.
fn samples(curve: &PCurve, chart: &Chart) -> Vec<(f64, Point2)> {
    let mut steps = match curve {
        PCurve::Line2 { .. } if chart.period.0.is_none() && chart.period.1.is_none() => 1,
        _ => 8,
    };
    loop {
        let points: Vec<(f64, Point2)> = (0..=steps)
            .map(|step| {
                let t = step as f64 / steps as f64;
                (t, curve.point_at(t))
            })
            .collect();
        let flat = points.windows(2).all(|pair| {
            let (from, to) = (pair[0], pair[1]);
            let chord = Point2::new((from.1.x + to.1.x) * 0.5, (from.1.y + to.1.y) * 0.5);
            let middle = curve.point_at((from.0 + to.0) * 0.5);
            chart.apart(chord, middle) <= 4.0
        });
        if flat || steps >= 512 {
            return points;
        }
        steps *= 2;
    }
}

/// The parameter on a chart curve nearest a point of the chart, by its own samples and a
/// golden-section refinement down to parameter precision. A fixed step count can move the end of a long edge.
fn nearest_parameter(curve: &PCurve, at: Point2, chart: &Chart) -> Option<f64> {
    let sampled = samples(curve, chart);
    let step = 1.0 / (sampled.len() as f64 - 1.0).max(1.0);
    let (best, _) = sampled
        .into_iter()
        .min_by(|one, other| chart.apart(one.1, at).total_cmp(&chart.apart(other.1, at)))?;
    let mut low = (best - step).clamp(0.0, 1.0);
    let mut high = (best + step).clamp(0.0, 1.0);
    let ratio = (5.0_f64.sqrt() - 1.0) * 0.5;
    while high - low > f64::EPSILON {
        let one = high - (high - low) * ratio;
        let two = low + (high - low) * ratio;
        if chart.apart(curve.point_at(one), at) <= chart.apart(curve.point_at(two), at) {
            high = two;
        } else {
            low = one;
        }
    }
    Some((low + high) * 0.5)
}

// ---------------------------------------------------------------------------------------------
// Cutting the curves at the imprint
// ---------------------------------------------------------------------------------------------

/// A chart point and its point in space: what one end of an arc is.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Node {
    uv: Point2,
    point: Point3,
}

/// The nodes an arrangement is built from, merged so that one surface point is one node.
#[derive(Default)]
struct Nodes {
    points: Vec<Node>,
}

impl Nodes {
    fn node(&mut self, uv: Point2, point: Point3, chart: &Chart) -> usize {
        // shortcut: a scan of the nodes found so far. A face's arrangement is tens of nodes; a
        // face cut into thousands would want the grid back. Upgrade when a face carries thousands.
        for (index, node) in self.points.iter().enumerate() {
            if chart.apart(node.uv, uv) <= NODE_MERGE {
                return index;
            }
        }
        self.points.push(Node { uv, point });
        self.points.len() - 1
    }
}

/// One piece of a cut or a rim, travelling `from` its first node `to` its second.
struct Arc {
    from: usize,
    to: usize,
    curve: CurveDef,
    pcurve: PCurve,
}

/// Cut one source at its imprint parameters and add the pieces.
fn append_arcs(
    source: &Source,
    chart: &Chart,
    nodes: &mut Nodes,
    arcs: &mut Vec<Arc>,
) -> Result<(), FaceSplitError> {
    let mut params = vec![0.0];
    let mut interior: Vec<f64> = source
        .params
        .iter()
        .copied()
        .filter(|param| *param > 1e-9 && *param < 1.0 - 1e-9)
        .collect();
    interior.sort_by(f64::total_cmp);
    interior.dedup_by(|one, other| (*one - *other).abs() <= 1e-9);
    params.extend(interior);
    params.push(1.0);
    if source.closed {
        let start_pt = source.pcurve.point_at(0.0);
        let end_pt = source.pcurve.point_at(1.0);
        let seam_node = nodes.node(start_pt, source.curve.point_at(0.0), chart);
        let distinct_interior = params[1..params.len() - 1].iter().any(|&p| {
            let pt = source.pcurve.point_at(p);
            let n = nodes.node(pt, source.curve.point_at(p), chart);
            n != seam_node && chart.apart(pt, start_pt) > 1.0 && chart.apart(pt, end_pt) > 1.0
        });
        if !distinct_interior {
            params = vec![0.0, 0.5, 1.0];
        }
    }
    for pair in params.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        if to - from <= 1e-12 {
            continue;
        }
        let pcurve = sub_pcurve(&source.pcurve, from, to)?;
        let curve = sub_curve(&source.curve, from, to)?;
        let one = nodes.node(
            source.pcurve.point_at(from),
            source.curve.point_at(from),
            chart,
        );
        let other = nodes.node(source.pcurve.point_at(to), source.curve.point_at(to), chart);
        if one == other {
            continue;
        }
        arcs.push(Arc {
            from: one,
            to: other,
            curve,
            pcurve,
        });
    }
    Ok(())
}

/// The part of a spline between two of its own parameters, as a spline.
fn sub_spline(spline: &NurbsCurve, from: f64, to: f64) -> Option<NurbsCurve> {
    let [low, high] = spline.domain();
    if !(low.is_finite() && high > low && from < to) {
        return None;
    }
    let width = high - low;
    let (from, to) = (low + width * from, low + width * to);
    let mut piece = spline.clone();
    if from > low + width * 1e-12 {
        let (_, right) = nurbs_ops::split_curve(&piece, from).ok()?;
        piece = right;
    }
    if to < high - width * 1e-12 {
        let (left, _) = nurbs_ops::split_curve(&piece, to).ok()?;
        piece = left;
    }
    Some(piece)
}

fn sub_spline_2d(spline: &NurbsCurve2, from: f64, to: f64) -> Option<NurbsCurve2> {
    let lifted = NurbsCurve {
        degree: spline.degree,
        control: spline
            .control
            .iter()
            .map(|point| Point3::new(point.x, point.y, 0.0))
            .collect(),
        weights: spline.weights.clone(),
        knots: spline.knots.clone(),
    };
    let piece = sub_spline(&lifted, from, to)?;
    Some(NurbsCurve2 {
        degree: piece.degree,
        control: piece
            .control
            .iter()
            .map(|point| Point2::new(point.x, point.y))
            .collect(),
        weights: piece.weights,
        knots: piece.knots,
    })
}

/// The part of a curve between two of its normalized parameters, in the same kind of curve.
fn sub_curve(curve: &CurveDef, from: f64, to: f64) -> Result<CurveDef, FaceSplitError> {
    if from <= 1e-12 && to >= 1.0 - 1e-12 {
        return Ok(curve.clone());
    }
    let part = to - from;
    Ok(match curve {
        CurveDef::Line {
            origin: _,
            direction,
            length,
        } => CurveDef::Line {
            origin: curve.point_at(from),
            direction: *direction,
            length: *length * part,
        },
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => CurveDef::Circle {
            centre: *centre,
            normal: *normal,
            radius: *radius,
            start: start + span * from,
            span: span * part,
        },
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => CurveDef::Ellipse {
            centre: *centre,
            normal: *normal,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span * from,
            span: span * part,
        },
        CurveDef::CylinderSeam {
            first_origin,
            first_axis,
            second_origin,
            second_axis,
            radius,
            branch,
            start,
            span,
        } => CurveDef::CylinderSeam {
            first_origin: *first_origin,
            first_axis: *first_axis,
            second_origin: *second_origin,
            second_axis: *second_axis,
            radius: *radius,
            branch: *branch,
            start: start + span * from,
            span: span * part,
        },
        CurveDef::Nurbs(spline) => CurveDef::Nurbs(sub_spline(spline, from, to).ok_or(
            FaceSplitError::DegenerateSplit("a spline that will not split at its imprint"),
        )?),
    })
}

/// The part of a pcurve between two of its normalized parameters, in the same kind of curve.
fn sub_pcurve(pcurve: &PCurve, from: f64, to: f64) -> Result<PCurve, FaceSplitError> {
    if from <= 1e-12 && to >= 1.0 - 1e-12 {
        return Ok(pcurve.clone());
    }
    let part = to - from;
    Ok(match pcurve {
        PCurve::Line2 { .. } => PCurve::Line2 {
            from: pcurve.point_at(from),
            to: pcurve.point_at(to),
        },
        PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => PCurve::Circle2 {
            centre: *centre,
            radius: *radius,
            start: start + span * from,
            span: span * part,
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
            start: start + span * from,
            span: span * part,
        },
        PCurve::Nurbs2(spline) => PCurve::Nurbs2(sub_spline_2d(spline, from, to).ok_or(
            FaceSplitError::DegenerateSplit("a pcurve that will not split at its imprint"),
        )?),
    })
}

/// The same pcurve moved by whole periods along its first parameter.
fn shift_u(pcurve: &PCurve, by: f64) -> PCurve {
    shift_uv(pcurve, by, 0.0)
}

/// The same pcurve moved by whole periods along its second parameter.
fn shift_v(pcurve: &PCurve, by: f64) -> PCurve {
    shift_uv(pcurve, 0.0, by)
}

/// The same pcurve moved by `(du, dv)` in the chart.
fn shift_uv(pcurve: &PCurve, du: f64, dv: f64) -> PCurve {
    if du == 0.0 && dv == 0.0 {
        return pcurve.clone();
    }
    let moved = |point: Point2| Point2::new(point.x + du, point.y + dv);
    match pcurve {
        PCurve::Line2 { from, to } => PCurve::Line2 {
            from: moved(*from),
            to: moved(*to),
        },
        PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => PCurve::Circle2 {
            centre: moved(*centre),
            radius: *radius,
            start: *start,
            span: *span,
        },
        PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => PCurve::Ellipse2 {
            centre: moved(*centre),
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: *start,
            span: *span,
        },
        PCurve::Nurbs2(spline) => PCurve::Nurbs2(NurbsCurve2 {
            degree: spline.degree,
            control: spline.control.iter().map(|point| moved(*point)).collect(),
            weights: spline.weights.clone(),
            knots: spline.knots.clone(),
        }),
    }
}

// ---------------------------------------------------------------------------------------------
// The planar arrangement
// ---------------------------------------------------------------------------------------------

fn start_node(arcs: &[Arc], half: usize) -> usize {
    if half.is_multiple_of(2) {
        arcs[half / 2].from
    } else {
        arcs[half / 2].to
    }
}

fn end_node(arcs: &[Arc], half: usize) -> usize {
    if half.is_multiple_of(2) {
        arcs[half / 2].to
    } else {
        arcs[half / 2].from
    }
}

/// The direction a half-edge leaves its node, and the side it turns to over a short step.
///
/// The direction is read a tiny step along the arc rather than across a quarter of it: the chord of
/// a quarter of a 330-degree arc is some forty degrees away from where the arc actually leaves, and
/// a cyclic order built from it inverts the wedges at a shallow corner. Two arcs that leave in the
/// same direction are ordered by which way they turn there, and the direction itself is rounded to
/// a nanoradian grid first so that near-identical tangents are decided by that turn rather than by
/// the last bits of their arctangent.
fn half_key(arc: &Arc, forward: bool) -> (i64, f64, f64) {
    let (from, to) = if forward { (0.0, 1.0) } else { (1.0, 0.0) };
    let span = to - from;
    let one = arc.pcurve.point_at(from);
    let two = arc.pcurve.point_at(from + span * 1e-6);
    let three = arc.pcurve.point_at(from + span * 1e-4);
    let angle = (two.y - one.y)
        .atan2(two.x - one.x)
        .rem_euclid(std::f64::consts::TAU);
    let turn = orient2d(one, two, three);
    ((angle / 1e-9).round() as i64, turn, angle)
}

/// The minimal cycles of the half-edge arrangement, each keeping the material on its left.
fn trace(arcs: &[Arc], node_count: usize) -> Vec<Vec<usize>> {
    let halves = arcs.len() * 2;
    let mut outgoing: Vec<Vec<usize>> = vec![Vec::new(); node_count];
    for half in 0..halves {
        outgoing[start_node(arcs, half)].push(half);
    }
    let keys: Vec<(i64, f64, f64)> = (0..halves)
        .map(|half| half_key(&arcs[half / 2], half.is_multiple_of(2)))
        .collect();
    for list in &mut outgoing {
        list.sort_by(|one, other| {
            keys[*one]
                .0
                .cmp(&keys[*other].0)
                .then(keys[*one].1.total_cmp(&keys[*other].1))
                .then(keys[*one].2.total_cmp(&keys[*other].2))
                .then(one.cmp(other))
        });
    }
    let mut position = vec![0usize; halves];
    for list in &outgoing {
        for (index, half) in list.iter().enumerate() {
            position[*half] = index;
        }
    }
    // At the node a half-edge arrives at, the next one is the first met turning clockwise from the
    // way it came: tracing that keeps the face on the left of every arrival, which is the side the
    // material is on.
    let mut next = vec![0usize; halves];
    for half in 0..halves {
        let list = &outgoing[end_node(arcs, half)];
        let back = position[half ^ 1];
        next[half] = list[(back + list.len() - 1) % list.len()];
    }
    let mut visited = vec![false; halves];
    let mut cycles = Vec::new();
    for half in 0..halves {
        if visited[half] {
            continue;
        }
        let mut cycle = Vec::new();
        let mut current = half;
        while !visited[current] {
            visited[current] = true;
            cycle.push(current);
            current = next[current];
        }
        cycles.push(cycle);
    }
    cycles
}

/// The cycle's outline in a chart that stays continuous as it wraps.
fn cycle_polygon(cycle: &[usize], arcs: &[Arc], chart: &Chart) -> Vec<Point2> {
    let mut points: Vec<Point2> = Vec::new();
    let mut previous: Option<Point2> = None;
    for &half in cycle {
        let arc = &arcs[half / 2];
        walk_polyline(
            &arc.pcurve,
            half.is_multiple_of(2),
            chart,
            &mut points,
            &mut previous,
        );
    }
    points
}

/// Append one curve's samples to a ring, walked in the given direction, and keep the chart
/// continuous across periods.
///
/// The samples are the adaptive polyline the imprint is found on, not a fixed handful per arc: a
/// sixteen-gon standing in for a circle is a fifth of a millimetre inside it, which is far more
/// than the distance a witness point is moved, and it would put a probe outside its own face.
fn walk_polyline(
    pcurve: &PCurve,
    forward: bool,
    chart: &Chart,
    points: &mut Vec<Point2>,
    previous: &mut Option<Point2>,
) {
    let sampled = samples(pcurve, chart);
    let steps = sampled.len() - 1;
    for step in 0..steps {
        let at = if forward { step } else { steps - step };
        let mut point = sampled[at].1;
        if let Some(last) = previous {
            point.x = chart.continued(chart.period.0, point.x, last.x);
            point.y = chart.continued(chart.period.1, point.y, last.y);
        }
        points.push(point);
        *previous = Some(point);
    }
    let end_at = if forward { steps } else { 0 };
    let mut end_point = sampled[end_at].1;
    if let Some(last) = previous {
        end_point.x = chart.continued(chart.period.0, end_point.x, last.x);
        end_point.y = chart.continued(chart.period.1, end_point.y, last.y);
    }
    *previous = Some(end_point);
}

fn signed_area(polygon: &[Point2]) -> f64 {
    if polygon.len() < 3 {
        return 0.0;
    }
    let mut total = 0.0;
    let mut previous = polygon[polygon.len() - 1];
    for point in polygon {
        total += previous.x * point.y - point.x * previous.y;
        previous = *point;
    }
    total * 0.5
}

/// A point just inside the cycle: on one of its arcs, moved along the true perpendicular until the
/// cycle's own winding confirms which side the probe landed on.
///
/// The step is the cycle's own size, not the face's: a thousandth of a long plate is wider than a
/// small punched hole, and a probe that starts outside its own cycle can never witness it. The step
/// is halved until the crossing number agrees with the sign of the cycle's own area, and another
/// arc is tried when no step on this one agrees.
/// Invert a 3D boundary curve onto a surface (such as NURBS) when no analytic `PCurve` exists.
fn invert_curve_pcurve(
    surface: &SurfaceDef,
    curve: &CurveDef,
    domain: Option<Domain>,
    chart: &Chart,
    tolerance: Tolerance,
) -> Option<PCurve> {
    const STEPS: usize = 32;
    let invert_tol = (tolerance.linear * 0.1).max(1e-12);
    let admit_tol = (tolerance.linear * 100.0).max(1e-6);
    let mut control = Vec::with_capacity(STEPS + 1);
    let mut previous: Option<(f64, f64)> = None;
    for step in 0..=STEPS {
        let point = curve.point_at(step as f64 / STEPS as f64);
        let (mut u, mut v) = pcurve::parameters(surface, point)
            .or_else(|| surface.invert(point, domain, invert_tol))?;
        if surface.eval(u, v).point.distance(point) > admit_tol {
            return None;
        }
        if let Some((last_u, last_v)) = previous {
            u = chart.continued(chart.period.0, u, last_u);
            v = chart.continued(chart.period.1, v, last_v);
        }
        previous = Some((u, v));
        control.push(Point2::new(u, v));
    }
    let mut knots = vec![0.0, 0.0];
    for step in 1..STEPS {
        knots.push(step as f64 / STEPS as f64);
    }
    knots.push(1.0);
    knots.push(1.0);
    NurbsCurve2::new(1, control, vec![1.0; STEPS + 1], knots)
        .ok()
        .map(PCurve::Nurbs2)
}

fn segments_cross(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let o1 = orient2d(a, b, c);
    let o2 = orient2d(a, b, d);
    let o3 = orient2d(c, d, a);
    let o4 = orient2d(c, d, b);
    (o1 > 0.0) != (o2 > 0.0) && (o3 > 0.0) != (o4 > 0.0)
}

/// A cycle's outline in the chart, with the box it reaches: a probe is only crossed against the
/// outlines whose box it meets.
struct Outline {
    points: Vec<Point2>,
    bounds: Bounds2,
}

impl Outline {
    fn of(points: Vec<Point2>) -> Self {
        Self {
            bounds: Bounds2::of(&points),
            points,
        }
    }
}

/// A chart rectangle.
#[derive(Clone, Copy)]
struct Bounds2 {
    low: Point2,
    high: Point2,
}

impl Bounds2 {
    fn of(points: &[Point2]) -> Self {
        let mut low = Point2::new(f64::INFINITY, f64::INFINITY);
        let mut high = Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
        for point in points {
            low.x = low.x.min(point.x);
            low.y = low.y.min(point.y);
            high.x = high.x.max(point.x);
            high.y = high.y.max(point.y);
        }
        Self { low, high }
    }

    fn width(self) -> f64 {
        self.high.x - self.low.x
    }

    fn height(self) -> f64 {
        self.high.y - self.low.y
    }

    fn overlaps(self, other: Self) -> bool {
        self.low.x <= other.high.x
            && other.low.x <= self.high.x
            && self.low.y <= other.high.y
            && other.low.y <= self.high.y
    }
}

fn cycle_representative(
    cycle_index: usize,
    cycle: &[usize],
    outlines: &[Outline],
    area: f64,
    arcs: &[Arc],
    region: &[Vec<Point2>],
    chart: &Chart,
) -> Point2 {
    let polygon = &outlines[cycle_index].points;
    let extent = outlines[cycle_index]
        .bounds
        .width()
        .max(outlines[cycle_index].bounds.height())
        .max(f64::MIN_POSITIVE);
    // A material cycle holds its interior on the left; a hole's cycle holds the face's material on
    // the left, which is outside the hole's own outline.
    let inside = area > 0.0;
    let mut candidate = polygon[0];
    for &half in cycle {
        let arc = &arcs[half / 2];
        let (from, to) = if half.is_multiple_of(2) {
            (0.0, 1.0)
        } else {
            (1.0, 0.0)
        };
        for along in [0.5, 0.25, 0.75] {
            let t = from + (to - from) * along;
            let point = arc.pcurve.point_at(t);
            let near = arc.pcurve.point_at(t + (to - from) * 0.01);
            let (dx, dy) = (near.x - point.x, near.y - point.y);
            let length = dx.hypot(dy);
            if !(length.is_finite() && length > 0.0) {
                continue;
            }
            let mut reach = extent * 1e-3;
            for _ in 0..40 {
                let probe =
                    Point2::new(point.x - dy / length * reach, point.y + dx / length * reach);
                candidate = probe;
                let reach_box = Bounds2::of(&[point, probe]);
                let crosses_other = outlines.iter().enumerate().any(|(idx, other)| {
                    let points = &other.points;
                    idx != cycle_index
                        && points.len() >= 2
                        && other.bounds.overlaps(reach_box)
                        && (0..points.len()).any(|k| {
                            segments_cross(point, probe, points[k], points[(k + 1) % points.len()])
                        })
                });
                if !crosses_other
                    && crosses(polygon, probe) == inside
                    && point_in_region(probe, region, chart)
                {
                    return probe;
                }
                reach *= 0.5;
            }
        }
    }
    candidate
}

/// The face's material in the chart: its outer boundary and its holes, each a closed ring.
fn region_polygons(boundary: &[Source], loops: &[Vec<usize>], chart: &Chart) -> Vec<Vec<Point2>> {
    let mut region = Vec::new();
    for members in loops {
        let mut points = Vec::new();
        let mut previous: Option<Point2> = None;
        for member in members {
            let source = &boundary[*member];
            walk_polyline(
                &source.pcurve,
                source.forward,
                chart,
                &mut points,
                &mut previous,
            );
        }
        if points.len() >= 3 {
            region.push(points);
        }
    }
    region
}

fn region_area(region: &[Vec<Point2>]) -> f64 {
    region.iter().map(|polygon| signed_area(polygon)).sum()
}

fn point_in_region(point: Point2, region: &[Vec<Point2>], chart: &Chart) -> bool {
    for (du, dv) in chart.turns() {
        let probe = Point2::new(point.x + du, point.y + dv);
        let mut inside = false;
        for polygon in region {
            inside ^= crosses(polygon, probe);
        }
        if inside {
            return true;
        }
    }
    false
}

fn inside_polygon(point: Point2, polygon: &[Point2], chart: &Chart) -> bool {
    chart
        .turns()
        .into_iter()
        .any(|(du, dv)| crosses(polygon, Point2::new(point.x + du, point.y + dv)))
}

/// The crossing number of a ray from `point`: odd inside, even outside.
fn crosses(polygon: &[Point2], point: Point2) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    let mut previous = polygon[polygon.len() - 1];
    let mut inside = false;
    for current in polygon {
        if (current.y > point.y) != (previous.y > point.y) {
            let where_ = (previous.x - current.x) * (point.y - current.y)
                / (previous.y - current.y)
                + current.x;
            if point.x < where_ {
                inside = !inside;
            }
        }
        previous = *current;
    }
    inside
}

// ---------------------------------------------------------------------------------------------
// The sheet
// ---------------------------------------------------------------------------------------------

struct CycleGeometry {
    area: f64,
    polygon: Vec<Point2>,
    representative: Point2,
    inside: bool,
}

/// Turn the chosen cycles into a sheet of faces that share every imprinted edge.
#[allow(clippy::too_many_arguments)]
fn assemble(
    face: &Face,
    surface: &SurfaceDef,
    cycles: &[Vec<usize>],
    faces: &[usize],
    holes: &[Vec<usize>],
    arcs: &[Arc],
    nodes: &Nodes,
    turned: bool,
    face_id: EntityId,
    tolerance: Tolerance,
) -> Result<FaceSplitResult, FaceSplitError> {
    let mut selected: Vec<usize> = faces
        .iter()
        .chain(holes.iter().flatten())
        .copied()
        .collect();
    selected.sort_unstable();
    selected.dedup();

    // Identities are creation history: nodes in their own order, then the arcs they bound, then
    // the faces. Two runs over the same input therefore mint the same ids in the same order (K0).
    let mut builder = Builder::new().journalled();
    let mut node_ids: BTreeMap<usize, EntityId> = BTreeMap::new();
    for &cycle in &selected {
        for &half in &cycles[cycle] {
            let arc = &arcs[half / 2];
            for node in [arc.from, arc.to] {
                node_ids.entry(node).or_insert_with(|| builder.id());
            }
        }
    }
    let mut arcs_used: Vec<usize> = Vec::new();
    for &cycle in &selected {
        for &half in &cycles[cycle] {
            arcs_used.push(half / 2);
        }
    }
    arcs_used.sort_unstable();
    arcs_used.dedup();

    let mut curves: Vec<CurveDef> = Vec::with_capacity(arcs_used.len());
    let mut edges: Vec<Edge> = Vec::with_capacity(arcs_used.len());
    let mut edge_of_arc: BTreeMap<usize, EntityId> = BTreeMap::new();
    for &index in &arcs_used {
        let arc = &arcs[index];
        let id = builder.id();
        curves.push(arc.curve.clone());
        edges.push(Edge {
            id,
            curve: CurveRef(curves.len() - 1),
            vertices: [node_ids[&arc.from], node_ids[&arc.to]],
            tolerance,
        });
        edge_of_arc.insert(index, id);
    }
    let mut vertices: Vec<Vertex> = node_ids
        .iter()
        .map(|(node, id)| Vertex {
            id: *id,
            point: nodes.points[*node].point,
            tolerance,
        })
        .collect();

    let mut face_ids: Vec<EntityId> = Vec::new();
    let mut faces_out: Vec<Face> = Vec::new();
    for (slot, cycle) in faces.iter().enumerate() {
        let id = builder.id();
        face_ids.push(id);
        let mut loops = vec![loop_of(&cycles[*cycle], arcs, &edge_of_arc, false, turned)];
        for hole in &holes[slot] {
            loops.push(loop_of(&cycles[*hole], arcs, &edge_of_arc, true, turned));
        }
        faces_out.push(Face {
            id,
            surface: SurfaceRef(0),
            sense: face.sense,
            loops,
            domain: None,
            tolerance,
        });
    }

    // `Body::edge` and `Body::vertex` binary-search ids in order, so the arrays are held that way.
    edges.sort_by_key(|edge| edge.id.value());
    vertices.sort_by_key(|vertex| vertex.id.value());
    let sheet = Body {
        id: builder.id(),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell::new(faces_out)],
        edges,
        vertices,
        surfaces: vec![surface.clone()],
        curves,
        tolerance,
    };
    let mut journal = builder.take_journal().unwrap_or_default();
    journal.split(face_id, face_ids.clone());
    crate::validate::validate(&sheet).map_err(|error| FaceSplitError::Topology(error.check()))?;
    Ok(FaceSplitResult {
        sheet,
        face_ids,
        journal,
    })
}

/// One loop over a cycle's half-edges.
///
/// A cycle already keeps the material on its left, so a hole's own cycle walks the way a hole loop
/// does — opposite to the face whose boundary it sits inside — and needs no reversal. A face whose
/// own loops run the other way round in the chart gets every loop reversed, order and sense
/// together, so the pieces it becomes are stated the way it stated itself.
fn loop_of(
    cycle: &[usize],
    arcs: &[Arc],
    edge_of_arc: &BTreeMap<usize, EntityId>,
    internal: bool,
    turned: bool,
) -> Loop {
    let walking: Vec<usize> = if turned {
        cycle.iter().rev().map(|half| half ^ 1).collect()
    } else {
        cycle.to_vec()
    };
    let coedges = walking
        .iter()
        .map(|half| {
            let index = half / 2;
            Coedge {
                edge: edge_of_arc[&index],
                sense: if half.is_multiple_of(2) {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
                pcurve: Some(arcs[index].pcurve.clone()),
            }
        })
        .collect();
    Loop {
        coedges,
        split: None,
        internal,
    }
}
