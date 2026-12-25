//! Exact differential curvature comb sampling for B-Rep edges and faces.
//!
//! Edges are evaluated analytically (`Line`, `Circle`, `Ellipse`) or via exact rational
//! second derivatives (`nurbs_ops::evaluate_curve_d2` for `Nurbs`), orienting quills along
//! the Frenet principal normal. Faces are evaluated along deterministic `(u, v)` isoparametric
//! curves inside `Face::domain` (trimmed to face loops via `classify::PreparedFaceTrim`)
//! calling [`SurfaceEval::curvature`] directly, orienting quills along the outward surface
//! normal (`Face::sense`) and skipping parametric singularities cleanly without `NaN` or `Inf`.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{FRAC_PI_2, TAU};

use cadio_model::{
    Body, CurveDef, Domain, Edge, EntityId, Face, Point3, Sense, SurfaceDef, Vector3,
};

use crate::classify::{Cap, PreparedFaceTrim, usable_domain};
use crate::error::KernelError;
use crate::nurbs_ops::evaluate_curve_d2;
use crate::pcurve;
use crate::surface_eval::{SurfaceCurvature, SurfaceEval, generator_derivatives};

/// Upper bound on samples per curve or isoparametric strand.
pub const MAX_COMB_SAMPLES: usize = 1024;
/// Upper bound on isoparametric curves per parameter direction on a face.
pub const MAX_ISO_CURVES: usize = 64;

/// Curvature scalar evaluated for a surface curvature comb.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CurvatureMetric {
    /// Gaussian curvature `K = k1 * k2` (`1 / unit^2`).
    Gaussian,
    /// Mean curvature `H = (k1 + k2) / 2` (`1 / unit`).
    #[default]
    Mean,
    /// Maximum signed principal curvature `k1` (`1 / unit`).
    PrincipalMax,
    /// Minimum signed principal curvature `k2` (`1 / unit`).
    PrincipalMin,
}

impl CurvatureMetric {
    /// Extract this metric's scalar value from a [`SurfaceCurvature`].
    pub fn select(self, curvature: SurfaceCurvature) -> f64 {
        match self {
            Self::Gaussian => curvature.gaussian,
            Self::Mean => curvature.mean,
            Self::PrincipalMax => curvature.principal[0],
            Self::PrincipalMin => curvature.principal[1],
        }
    }

    /// Canonical lowercase identifier for this metric.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gaussian => "gaussian",
            Self::Mean => "mean",
            Self::PrincipalMax => "principal_max",
            Self::PrincipalMin => "principal_min",
        }
    }
}

/// Configuration for curvature comb evaluation on B-Rep edges and/or faces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurvatureCombOptions {
    /// Curvature metric evaluated for face isoparametric curves.
    pub metric: CurvatureMetric,
    /// Number of parameter samples along each curve or isoparametric line (`>= 2`).
    pub samples: usize,
    /// Number of isoparametric curves per parameter direction `(u, v)` on each face (`>= 1`).
    pub iso_curves: usize,
    /// Positive finite quill length scale factor (`quill_length = |curvature| * scale`).
    pub scale: f64,
    /// Whether to sample B-Rep faces.
    pub include_faces: bool,
    /// Whether to sample B-Rep edges.
    pub include_edges: bool,
}

impl Default for CurvatureCombOptions {
    fn default() -> Self {
        Self {
            metric: CurvatureMetric::Mean,
            samples: 24,
            iso_curves: 4,
            scale: 10.0,
            include_faces: true,
            include_edges: false,
        }
    }
}

impl CurvatureCombOptions {
    fn validate(&self) -> Result<(), KernelError> {
        if self.samples < 2 {
            return Err(KernelError::Degenerate {
                what: "curvature comb samples must be at least 2",
            });
        }
        if self.samples > MAX_COMB_SAMPLES {
            return Err(KernelError::Degenerate {
                what: "curvature comb samples exceed maximum",
            });
        }
        if self.include_faces && self.iso_curves == 0 {
            return Err(KernelError::Degenerate {
                what: "curvature comb iso_curves must be at least 1",
            });
        }
        if self.iso_curves > MAX_ISO_CURVES {
            return Err(KernelError::Degenerate {
                what: "curvature comb iso_curves exceed maximum",
            });
        }
        if !self.scale.is_finite() || self.scale <= 0.0 {
            return Err(KernelError::Degenerate {
                what: "curvature comb scale must be positive and finite",
            });
        }
        Ok(())
    }
}

/// One exact curvature comb sample with base point, quill direction, and quill tip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CombSample {
    /// Exact point on the B-Rep curve or surface.
    pub point: Point3,
    /// Outward surface normal (for faces) or Frenet principal normal (for edges); zero where flat.
    pub normal: Vector3,
    /// Quill endpoint `point + normal * (|curvature| * scale)`.
    pub quill_end: Point3,
    /// Selected signed curvature metric value (or unsigned curve curvature `kappa >= 0` for edges).
    pub curvature: f64,
    /// Full differential surface curvature (`None` for 1D edge samples).
    pub surface_curvature: Option<SurfaceCurvature>,
    /// Curve parameter `[t, 0.0]` or surface parameter `[u, v]`.
    pub parameter: [f64; 2],
}

impl CombSample {
    /// Euclidean length of this sample's quill (`||quill_end - point||`).
    pub fn quill_length(&self) -> f64 {
        self.point.distance(self.quill_end)
    }
}

/// Kind of geometric curve carried by a [`CombStrand`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CombStrandKind {
    /// 3D B-Rep edge curve.
    Edge,
    /// Constant-`v` isoparametric curve sweeping `u` across a face domain.
    FaceIsoU,
    /// Constant-`u` isoparametric curve sweeping `v` across a face domain.
    FaceIsoV,
}

/// One contiguous strand of finite curvature comb samples.
///
/// Strands split cleanly across face trim boundaries (such as holes) and skipped
/// parametric singularities (such as sphere poles or cone apices).
#[derive(Clone, Debug, PartialEq)]
pub struct CombStrand {
    /// Owning B-Rep `Face` or `Edge` entity ID.
    pub entity_id: EntityId,
    pub kind: CombStrandKind,
    /// Ordered finite comb samples along this contiguous strand.
    pub samples: Vec<CombSample>,
}

/// Deterministic exact curvature comb evaluation result.
#[derive(Clone, Debug, PartialEq)]
pub struct CurvatureComb {
    pub metric: CurvatureMetric,
    pub scale: f64,
    pub strands: Vec<CombStrand>,
    pub skipped_singularities: usize,
    pub min_curvature: f64,
    pub max_curvature: f64,
}

impl CurvatureComb {
    /// Total number of individual samples across all strands.
    pub fn sample_count(&self) -> usize {
        self.strands.iter().map(|s| s.samples.len()).sum()
    }

    /// Number of samples with strictly positive quill length (`> 1e-12`).
    pub fn non_zero_quill_count(&self) -> usize {
        self.strands
            .iter()
            .flat_map(|s| &s.samples)
            .filter(|sample| sample.quill_length() > 1e-12)
            .count()
    }
}

/// Evaluate exact differential curvature comb samples along a single B-Rep edge.
pub fn sample_edge_comb(
    body: &Body,
    edge_id: EntityId,
    options: &CurvatureCombOptions,
) -> Result<CurvatureComb, KernelError> {
    options.validate()?;
    let edge =
        body.edges
            .iter()
            .find(|edge| edge.id == edge_id)
            .ok_or(KernelError::Degenerate {
                what: "edge entity id absent from body",
            })?;
    let mut strands = Vec::new();
    let mut skipped = 0usize;
    sample_edge_strands(body, edge, options, &mut strands, &mut skipped);
    Ok(finalize_comb(options, strands, skipped))
}

/// Evaluate exact [`SurfaceEval::curvature`] comb samples along `(u, v)` isoparametric curves
/// of a single B-Rep face, respecting `Face::sense` and skipping singularities cleanly.
pub fn sample_face_comb(
    body: &Body,
    face_id: EntityId,
    options: &CurvatureCombOptions,
) -> Result<CurvatureComb, KernelError> {
    options.validate()?;
    let face = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .find(|face| face.id == face_id)
        .ok_or(KernelError::Degenerate {
            what: "face entity id absent from body",
        })?;
    let mut strands = Vec::new();
    let mut skipped = 0usize;
    sample_face_strands(body, face, options, &mut strands, &mut skipped);
    Ok(finalize_comb(options, strands, skipped))
}

/// Evaluate exact curvature comb samples across a B-Rep body (optionally restricted to `entity_filter`).
///
/// Entities are traversed in deterministic `EntityId` order via `BTreeMap`. If `entity_filter`
/// contains any entity ID not present in the body's faces or edges, returns `KernelError::Degenerate`.
pub fn sample_body_comb(
    body: &Body,
    options: &CurvatureCombOptions,
    entity_filter: Option<&BTreeSet<EntityId>>,
) -> Result<CurvatureComb, KernelError> {
    options.validate()?;

    let faces: BTreeMap<EntityId, &Face> = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .map(|face| (face.id, face))
        .collect();
    let edges: BTreeMap<EntityId, &Edge> = body.edges.iter().map(|edge| (edge.id, edge)).collect();

    if let Some(filter) = entity_filter {
        for id in filter {
            let exists_face = options.include_faces && faces.contains_key(id);
            let exists_edge = options.include_edges && edges.contains_key(id);
            if !exists_face && !exists_edge {
                return Err(KernelError::Degenerate {
                    what: "entity id absent from body",
                });
            }
        }
    }

    let mut strands = Vec::new();
    let mut skipped = 0usize;

    if options.include_faces {
        for (id, face) in &faces {
            if entity_filter.is_some_and(|filter| !filter.contains(id)) {
                continue;
            }
            sample_face_strands(body, face, options, &mut strands, &mut skipped);
        }
    }

    if options.include_edges {
        for (id, edge) in &edges {
            if entity_filter.is_some_and(|filter| !filter.contains(id)) {
                continue;
            }
            sample_edge_strands(body, edge, options, &mut strands, &mut skipped);
        }
    }

    Ok(finalize_comb(options, strands, skipped))
}

fn finalize_comb(
    options: &CurvatureCombOptions,
    strands: Vec<CombStrand>,
    skipped_singularities: usize,
) -> CurvatureComb {
    let mut min_curvature = f64::INFINITY;
    let mut max_curvature = f64::NEG_INFINITY;
    for sample in strands.iter().flat_map(|strand| strand.samples.iter()) {
        if sample.curvature < min_curvature {
            min_curvature = sample.curvature;
        }
        if sample.curvature > max_curvature {
            max_curvature = sample.curvature;
        }
    }
    if !min_curvature.is_finite() || !max_curvature.is_finite() {
        min_curvature = 0.0;
        max_curvature = 0.0;
    }
    CurvatureComb {
        metric: options.metric,
        scale: options.scale,
        strands,
        skipped_singularities,
        min_curvature,
        max_curvature,
    }
}

fn point_is_finite(p: Point3) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.z.is_finite()
}

fn vec_is_finite(v: Vector3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

fn normalize_zero(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

fn sample_edge_strands(
    body: &Body,
    edge: &Edge,
    options: &CurvatureCombOptions,
    strands: &mut Vec<CombStrand>,
    skipped: &mut usize,
) {
    let Some(curve) = body.curve(edge.curve) else {
        return;
    };
    let mut current = Vec::with_capacity(options.samples);
    let denom = (options.samples - 1) as f64;
    for step in 0..options.samples {
        let t = (step as f64) / denom;
        match eval_curve_sample(curve, t, options.scale) {
            Some(sample) => current.push(sample),
            None => {
                *skipped += 1;
                if !current.is_empty() {
                    strands.push(CombStrand {
                        entity_id: edge.id,
                        kind: CombStrandKind::Edge,
                        samples: std::mem::take(&mut current),
                    });
                }
            }
        }
    }
    if !current.is_empty() {
        strands.push(CombStrand {
            entity_id: edge.id,
            kind: CombStrandKind::Edge,
            samples: current,
        });
    }
}

fn eval_curve_sample(curve: &CurveDef, t: f64, scale: f64) -> Option<CombSample> {
    let (point, principal_normal, curvature) = match curve {
        CurveDef::Line { .. } => {
            let point = curve.point_at(t);
            (point, Vector3::ZERO, 0.0)
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            if !radius.is_finite() || *radius <= 1e-12 || !start.is_finite() || !span.is_finite() {
                return None;
            }
            let (u, v) = CurveDef::basis(*normal);
            let angle = start + span * t;
            let (sin, cos) = angle.sin_cos();
            let radial = u * cos + v * sin;
            let point = *centre + radial * *radius;
            let principal_normal = (radial * -1.0).normalized()?;
            let curvature = 1.0 / *radius;
            (point, principal_normal, curvature)
        }
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            if !major.is_finite()
                || !minor.is_finite()
                || *major <= 1e-12
                || *minor <= 1e-12
                || !start.is_finite()
                || !span.is_finite()
            {
                return None;
            }
            let y_axis = normal.cross(*x_axis);
            let angle = start + span * t;
            let (sin, cos) = angle.sin_cos();
            let point = *centre + *x_axis * (*major * cos) + y_axis * (*minor * sin);
            let d1 = y_axis * (*minor * cos) - *x_axis * (*major * sin);
            let d2 = (*x_axis * (*major * cos) + y_axis * (*minor * sin)) * -1.0;
            let speed_sq = (*major * sin).powi(2) + (*minor * cos).powi(2);
            if !speed_sq.is_finite() || speed_sq <= 1e-24 {
                return None;
            }
            let curvature = (*major * *minor) / (speed_sq * speed_sq.sqrt());
            let tangent = d1.normalized()?;
            let perp = d2 - tangent * d2.dot(tangent);
            let principal_normal = perp.normalized().unwrap_or(Vector3::ZERO);
            (point, principal_normal, curvature)
        }
        CurveDef::Nurbs(nurbs) => {
            if nurbs.validate().is_err() {
                return None;
            }
            let [low, high] = nurbs.domain();
            let knot_t = low + (high - low) * t;
            let d2 = evaluate_curve_d2(nurbs, knot_t);
            let speed = d2.d1.length();
            if !speed.is_finite() || speed <= 1e-12 || !d2.curvature.is_finite() {
                return None;
            }
            let perp = d2.d2 - d2.tangent * d2.d2.dot(d2.tangent);
            let principal_normal = perp.normalized().unwrap_or(Vector3::ZERO);
            let curvature = if principal_normal == Vector3::ZERO {
                0.0
            } else {
                d2.curvature
            };
            (d2.point, principal_normal, curvature)
        }
        CurveDef::CylinderSeam { .. } => {
            let point = curve.point_at(t);
            let (d1, d2) = generator_derivatives(curve, t);
            let speed = d1.length();
            if !speed.is_finite() || speed <= 1e-12 {
                return None;
            }
            let tangent = d1 * (1.0 / speed);
            let curvature = d1.cross(d2).length() / (speed * speed * speed);
            if !curvature.is_finite() {
                return None;
            }
            let perp = d2 - tangent * d2.dot(tangent);
            let principal_normal = perp.normalized().unwrap_or(Vector3::ZERO);
            (point, principal_normal, curvature)
        }
    };

    let curvature = normalize_zero(curvature);
    if !point_is_finite(point) || !vec_is_finite(principal_normal) || !curvature.is_finite() {
        return None;
    }
    let quill_end = if curvature == 0.0 || principal_normal == Vector3::ZERO {
        point
    } else {
        point + principal_normal * (curvature.abs() * scale)
    };
    if !point_is_finite(quill_end) {
        return None;
    }

    Some(CombSample {
        point,
        normal: principal_normal,
        quill_end,
        curvature,
        surface_curvature: None,
        parameter: [t, 0.0],
    })
}

fn oriented_curvature(raw: SurfaceCurvature, sense: Sense) -> SurfaceCurvature {
    match sense {
        Sense::Forward => SurfaceCurvature {
            gaussian: normalize_zero(raw.gaussian),
            mean: normalize_zero(raw.mean),
            principal: [
                normalize_zero(raw.principal[0]),
                normalize_zero(raw.principal[1]),
            ],
        },
        Sense::Reversed => {
            let k0 = normalize_zero(-raw.principal[1]);
            let k1 = normalize_zero(-raw.principal[0]);
            SurfaceCurvature {
                gaussian: normalize_zero(raw.gaussian),
                mean: normalize_zero(-raw.mean),
                principal: [k0.max(k1), k0.min(k1)],
            }
        }
    }
}

fn resolve_face_domain(body: &Body, face: &Face, surface: &SurfaceDef) -> Option<Domain> {
    if let Some(domain) = usable_domain(face) {
        return Some(domain);
    }
    if let Some(cap) = Cap::of(body, face) {
        let ((u0, u1), (v0, v1)) = cap.range();
        if u1 > u0 && v1 > v0 {
            return Some(Domain::new(u0, u1, v0, v1));
        }
    }
    if let SurfaceDef::Nurbs(patch) = surface {
        let ([u0, u1], [v0, v1]) = patch.domain();
        if u1 > u0 && v1 > v0 {
            return Some(Domain::new(u0, u1, v0, v1));
        }
    }
    if matches!(surface, SurfaceDef::Sphere { .. }) {
        return Some(Domain::new(0.0, TAU, -FRAC_PI_2, FRAC_PI_2));
    }
    if matches!(surface, SurfaceDef::Torus { .. }) {
        return Some(Domain::new(0.0, TAU, 0.0, TAU));
    }
    infer_domain_from_loops(body, face, surface)
}

fn infer_domain_from_loops(body: &Body, face: &Face, surface: &SurfaceDef) -> Option<Domain> {
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    let tol = body.tolerance.linear().max(1e-6);

    for coedge in face.loops.iter().flat_map(|loop_| loop_.coedges.iter()) {
        if let Some(pc) = &coedge.pcurve {
            for step in 0..=8 {
                let pt = pc.point_at(step as f64 / 8.0);
                if pt.x.is_finite() && pt.y.is_finite() {
                    u_min = u_min.min(pt.x);
                    u_max = u_max.max(pt.x);
                    v_min = v_min.min(pt.y);
                    v_max = v_max.max(pt.y);
                }
            }
            continue;
        }
        let Some(edge) = body.edge(coedge.edge) else {
            continue;
        };
        let Some(curve) = body.curve(edge.curve) else {
            continue;
        };
        for step in 0..=8 {
            let p3 = curve.point_at(step as f64 / 8.0);
            let uv = pcurve::parameters(surface, p3)
                .or_else(|| surface.closest_point(p3, None, tol).map(|p| (p.u, p.v)));
            if let Some((u, v)) = uv
                && u.is_finite()
                && v.is_finite()
            {
                u_min = u_min.min(u);
                u_max = u_max.max(u);
                v_min = v_min.min(v);
                v_max = v_max.max(v);
            }
        }
    }

    let (period_u, period_v) = surface.period();
    if let Some(pu) = period_u
        && (!u_min.is_finite() || !u_max.is_finite() || (u_max - u_min) <= 1e-9)
    {
        u_min = 0.0;
        u_max = pu;
    }
    if let Some(pv) = period_v
        && (!v_min.is_finite() || !v_max.is_finite() || (v_max - v_min) <= 1e-9)
    {
        v_min = 0.0;
        v_max = pv;
    }

    (u_min.is_finite()
        && u_max.is_finite()
        && v_min.is_finite()
        && v_max.is_finite()
        && u_max > u_min
        && v_max > v_min)
        .then_some(Domain::new(u_min, u_max, v_min, v_max))
}

fn eval_surface_sample(
    surface: &SurfaceDef,
    sense: Sense,
    u: f64,
    v: f64,
    options: &CurvatureCombOptions,
) -> Option<CombSample> {
    let sample = surface.eval(u, v);
    if !point_is_finite(sample.point)
        || !vec_is_finite(sample.du)
        || !vec_is_finite(sample.dv)
        || !vec_is_finite(sample.normal)
    {
        return None;
    }

    // Detect parametric singularities (`||du x dv|| <= eps` or collapsed partial, e.g. sphere poles).
    let du_len = sample.du.length();
    let dv_len = sample.dv.length();
    let cross_len = sample.du.cross(sample.dv).length();
    let singular = !du_len.is_finite()
        || !dv_len.is_finite()
        || !cross_len.is_finite()
        || cross_len <= 1e-12
        || du_len <= 1e-11 * dv_len.max(1.0)
        || dv_len <= 1e-11 * du_len.max(1.0)
        || cross_len <= 1e-10 * (du_len * dv_len)
        || sample.normal == Vector3::ZERO;
    if singular {
        return None;
    }

    let raw_curvature = surface.curvature(u, v);
    if !raw_curvature.gaussian.is_finite()
        || !raw_curvature.mean.is_finite()
        || !raw_curvature.principal[0].is_finite()
        || !raw_curvature.principal[1].is_finite()
    {
        return None;
    }

    let oriented = oriented_curvature(raw_curvature, sense);
    let value = normalize_zero(options.metric.select(oriented));
    if !value.is_finite() {
        return None;
    }

    let outward_normal = sample.normal * sense.sign();
    let quill_end = if value == 0.0 {
        sample.point
    } else {
        sample.point + outward_normal * (value.abs() * options.scale)
    };
    if !point_is_finite(quill_end) {
        return None;
    }

    Some(CombSample {
        point: sample.point,
        normal: outward_normal,
        quill_end,
        curvature: value,
        surface_curvature: Some(oriented),
        parameter: [u, v],
    })
}

fn sample_face_strands(
    body: &Body,
    face: &Face,
    options: &CurvatureCombOptions,
    strands: &mut Vec<CombStrand>,
    skipped: &mut usize,
) {
    let Some(surface) = body.surface(face.surface) else {
        return;
    };
    let Some(domain) = resolve_face_domain(body, face, surface) else {
        return;
    };
    let trim = if face.loops.is_empty() {
        None
    } else {
        PreparedFaceTrim::new(body, face, body.tolerance)
    };
    let iso_count = options.iso_curves;
    let denom = (options.samples - 1) as f64;

    // Constant-v isoparametric curves (sweeping u across [u0, u1]).
    for iso in 0..iso_count {
        let v_frac = (iso + 1) as f64 / (iso_count + 1) as f64;
        let v = domain.v0 + (domain.v1 - domain.v0) * v_frac;
        let mut current = Vec::with_capacity(options.samples);
        for step in 0..options.samples {
            let u = domain.u0 + (domain.u1 - domain.u0) * (step as f64 / denom);
            if trim.as_ref().is_some_and(|t| !t.contains_uv((u, v))) {
                flush_strand(face.id, CombStrandKind::FaceIsoU, &mut current, strands);
                continue;
            }
            match eval_surface_sample(surface, face.sense, u, v, options) {
                Some(sample) => current.push(sample),
                None => {
                    *skipped += 1;
                    flush_strand(face.id, CombStrandKind::FaceIsoU, &mut current, strands);
                }
            }
        }
        flush_strand(face.id, CombStrandKind::FaceIsoU, &mut current, strands);
    }

    // Constant-u isoparametric curves (sweeping v across [v0, v1]).
    for iso in 0..iso_count {
        let u_frac = (iso + 1) as f64 / (iso_count + 1) as f64;
        let u = domain.u0 + (domain.u1 - domain.u0) * u_frac;
        let mut current = Vec::with_capacity(options.samples);
        for step in 0..options.samples {
            let v = domain.v0 + (domain.v1 - domain.v0) * (step as f64 / denom);
            if trim.as_ref().is_some_and(|t| !t.contains_uv((u, v))) {
                flush_strand(face.id, CombStrandKind::FaceIsoV, &mut current, strands);
                continue;
            }
            match eval_surface_sample(surface, face.sense, u, v, options) {
                Some(sample) => current.push(sample),
                None => {
                    *skipped += 1;
                    flush_strand(face.id, CombStrandKind::FaceIsoV, &mut current, strands);
                }
            }
        }
        flush_strand(face.id, CombStrandKind::FaceIsoV, &mut current, strands);
    }
}

fn flush_strand(
    entity_id: EntityId,
    kind: CombStrandKind,
    current: &mut Vec<CombSample>,
    strands: &mut Vec<CombStrand>,
) {
    if !current.is_empty() {
        strands.push(CombStrand {
            entity_id,
            kind,
            samples: std::mem::take(current),
        });
    }
}
