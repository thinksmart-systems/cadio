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

mod cycles;
mod imprint;
mod nurbs_trim;
mod window;

use cycles::{
    Outline, cycle_polygon, cycle_representative, inside_polygon, invert_curve_pcurve,
    point_in_region, region_area, region_polygons, signed_area, trace,
};
pub(crate) use imprint::contact_stops;
use imprint::{imprint, samples};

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
        Self::new(branch.curve(), branch.pcurve_a.clone(), branch.closed)
    }

    /// The cut the same intersection states on the **second** surface's patch.
    pub fn from_ssi_b(branch: &SsiBranch) -> Self {
        Self::new(branch.curve(), branch.pcurve_b.clone(), branch.closed)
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
    if !(tolerance.linear().is_finite()
        && tolerance.linear() > 0.0
        && tolerance.angular().is_finite()
        && tolerance.angular() > 0.0)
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
    if let SurfaceDef::Nurbs(patch) = surface {
        return nurbs_trim::split_nurbs_face(
            body, face_id, &face, surface, patch, splits, tolerance,
        );
    }
    let mut chart = Chart::new(surface, tolerance, face.domain);

    let (mut boundary, mut loops) = boundary_sources(body, &face, surface, &chart, tolerance)?;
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
    let (seam_u, seam_v) = if window::open_band(
        &face,
        surface,
        splits,
        &mut boundary,
        &mut loops,
        &mut chart,
        tolerance,
    )
    .is_some()
    {
        (true, false)
    } else {
        window::place_boundary(&face, &mut boundary, &chart)
    };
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

    let mut cuts = window::cut_sources(splits, surface, &chart, tolerance)?;
    if seam_u {
        chart.period.0 = None;
    }
    if seam_v {
        chart.period.1 = None;
    }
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
            let representative = cycle_representative(cycle_index, cycle, &outlines, area, &arcs);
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
            u_tol: tolerance.linear() / metric(along_u),
            v_tol: tolerance.linear() / metric(along_v),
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
    /// Pre-existing entity tolerance (`edge.tolerance` for boundary coedges, `None` for new cuts).
    tolerance: Option<Tolerance>,
    /// Pre-existing endpoint vertex tolerances along `curve` (`[t=0, t=1]`), if any.
    end_tolerances: [Option<Tolerance>; 2],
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
            let end_tolerances = [
                body.vertex(edge.vertices[0]).map(|v| v.tolerance),
                body.vertex(edge.vertices[1]).map(|v| v.tolerance),
            ];
            members.push(sources.len());
            sources.push(Source {
                curve,
                pcurve,
                closed,
                forward,
                tolerance: Some(edge.tolerance),
                end_tolerances,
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

// ---------------------------------------------------------------------------------------------
// Cutting the curves at the imprint
// ---------------------------------------------------------------------------------------------

/// A chart point and its point in space: what one end of an arc is.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Node {
    uv: Point2,
    point: Point3,
    tolerance: Option<Tolerance>,
}

/// The nodes an arrangement is built from, merged so that one surface point is one node.
#[derive(Default)]
struct Nodes {
    points: Vec<Node>,
}

impl Nodes {
    fn node(&mut self, uv: Point2, point: Point3, chart: &Chart) -> usize {
        self.node_with_tol(uv, point, None, chart)
    }

    fn node_with_tol(
        &mut self,
        uv: Point2,
        point: Point3,
        tol: Option<Tolerance>,
        chart: &Chart,
    ) -> usize {
        // shortcut: a scan of the nodes found so far. A face's arrangement is tens of nodes; a
        // face cut into thousands would want the grid back. Upgrade when a face carries thousands.
        for (index, node) in self.points.iter_mut().enumerate() {
            if chart.apart(node.uv, uv) <= NODE_MERGE {
                node.tolerance = match (node.tolerance, tol) {
                    (Some(a), Some(b)) => Some(a.union(b)),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                };
                return index;
            }
        }
        self.points.push(Node {
            uv,
            point,
            tolerance: tol,
        });
        self.points.len() - 1
    }
}

/// One piece of a cut or a rim, travelling `from` its first node `to` its second.
struct Arc {
    from: usize,
    to: usize,
    curve: CurveDef,
    pcurve: PCurve,
    tolerance: Option<Tolerance>,
}

/// Cut one source at its imprint parameters and add the pieces.
fn append_arcs(
    source: &Source,
    chart: &Chart,
    nodes: &mut Nodes,
    arcs: &mut Vec<Arc>,
) -> Result<(), FaceSplitError> {
    let mut interior: Vec<f64> = source
        .params
        .iter()
        .copied()
        .filter(|param| *param > 1e-9 && *param < 1.0 - 1e-9)
        .collect();
    interior.sort_by(f64::total_cmp);
    if source.closed {
        let start_pt = source.pcurve.point_at(0.0);
        let end_pt = source.pcurve.point_at(1.0);
        let seam_node = nodes.node(start_pt, source.curve.point_at(0.0), chart);
        let distinct_interior = interior.iter().any(|&p| {
            let pt = source.pcurve.point_at(p);
            let n = nodes.node(pt, source.curve.point_at(p), chart);
            n != seam_node && chart.apart(pt, start_pt) > 1.0 && chart.apart(pt, end_pt) > 1.0
        });
        if !distinct_interior {
            interior = vec![0.5];
        }
    }
    // Register both endpoints before interior marks so a nearby imprint
    // cannot move an existing corner just because of the edge direction.
    let mut node_at = |param: f64, tol: Option<Tolerance>| {
        nodes.node_with_tol(
            source.pcurve.point_at(param),
            source.curve.point_at(param),
            tol.or(source.tolerance),
            chart,
        )
    };
    let first = node_at(0.0, source.end_tolerances[0]);
    let last = node_at(1.0, source.end_tolerances[1]);

    // Adjacent marks naming one vertex need a single split parameter.
    // Discarding the short arc after trimming would leave a gap.
    let mut stops = vec![(0.0, first)];
    stops.extend(interior.into_iter().map(|t| (t, node_at(t, None))));
    stops.push((1.0, last));
    // The rim already owns the vertex. An extended cut may put its
    // endpoint and its actual crossing there. Keep the closer mark.
    stops.dedup_by(|next, kept| {
        if next.1 != kept.1 {
            return false;
        }
        let vertex = nodes.points[kept.1].point;
        let gap = |t| source.curve.point_at(t).distance(vertex);
        kept.0 = std::cmp::min_by(kept.0, next.0, |a, b| gap(*a).total_cmp(&gap(*b)));
        true
    });
    for &[(from, one), (to, other)] in stops.array_windows() {
        let pcurve = sub_pcurve(&source.pcurve, from, to)?;
        // A section on a rim splits the rim at its ends but contributes
        // no second path. Equal nodes alone cannot distinguish two arcs.
        if arcs.iter().any(|arc| {
            let same = arc.from == one && arc.to == other;
            (same || (arc.from == other && arc.to == one))
                && imprint::same_chord(&arc.pcurve, &pcurve, same, chart)
        }) {
            continue;
        }
        let curve = sub_curve(&source.curve, from, to)?;
        arcs.push(Arc {
            from: one,
            to: other,
            curve,
            pcurve,
            tolerance: source.tolerance,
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

    let face_tol = face.tolerance.union(tolerance);
    let merge_cap = tolerance.linear() * (NODE_MERGE + 1.0);
    let mut node_tols: BTreeMap<usize, Tolerance> = BTreeMap::new();
    let mut curves: Vec<CurveDef> = Vec::with_capacity(arcs_used.len());
    let mut edges: Vec<Edge> = Vec::with_capacity(arcs_used.len());
    let mut edge_of_arc: BTreeMap<usize, EntityId> = BTreeMap::new();
    for &index in &arcs_used {
        let arc = &arcs[index];
        let edge_tol = arc.tolerance.map_or(face_tol, |t| t.union(face_tol));
        for &node_idx in &[arc.from, arc.to] {
            let base = nodes.points[node_idx]
                .tolerance
                .map_or(edge_tol, |t| t.union(edge_tol));
            let d = crate::validate::distance_to_curve(&arc.curve, nodes.points[node_idx].point);
            let graded = if d.is_finite() && d > base.linear() && d <= merge_cap {
                base.with_linear(d * 1.05).unwrap_or(base)
            } else {
                base
            };
            node_tols
                .entry(node_idx)
                .and_modify(|cur| *cur = cur.union(graded))
                .or_insert(graded);
        }
        let id = builder.id();
        curves.push(arc.curve.clone());
        edges.push(Edge {
            id,
            curve: CurveRef(curves.len() - 1),
            vertices: [node_ids[&arc.from], node_ids[&arc.to]],
            tolerance: edge_tol,
        });
        edge_of_arc.insert(index, id);
    }
    let mut vertices: Vec<Vertex> = node_ids
        .iter()
        .map(|(node, id)| Vertex {
            id: *id,
            point: nodes.points[*node].point,
            tolerance: node_tols.get(node).copied().unwrap_or(face_tol),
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
            tolerance: face_tol,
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
