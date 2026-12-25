//! Typed fluent Rust DSL for Constrained 3D Sketches (`Sketch3D`).
//!
//! Lowers into portable `.cadio` commands (`doc.create_sketch_3d`, `sketch3d.add_line`,
//! `sketch3d.add_arc`, `sketch3d.add_spline`, `sketch3d.constrain`), validates and solves
//! upfront via `cadio-kernel::constraint::SketchSystem3`, and feeds directly into
//! `Part::sweep`, `Part::sweep_hollow_tube`, and `Weldment::build` spatial frames.

use std::collections::BTreeMap;
use std::fmt;

use cadio_kernel::constraint::{ConstraintStatus, SketchSystem3, SolveOptions};
use cadio_kernel::sketch3d_wire::lower_sketch3d_weldment_segments;
use cadio_model::commands::{
    CREATE_SKETCH_3D, CreateSketch3DParams, PlaneRef, SKETCH3D_ADD_ARC, SKETCH3D_ADD_LINE,
    SKETCH3D_ADD_SPLINE, SKETCH3D_CONSTRAIN, Sketch3DAddArcParams, Sketch3DAddLineParams,
    Sketch3DAddSplineParams, Sketch3DConstrainParams, Sketch3DConstraintSpec,
};
use cadio_model::{
    Axis3D, Plane, Point3, Record, Sketch3D as ModelSketch3D, Sketch3DConstraint, Tolerance,
    Vector3,
};
use serde_json::Value;

use crate::part::{IntoPlaneRef, IntoSweepPath, Part, SweepOptions, SweepSpineInput};
use crate::sketch::IntoMm;
use crate::unit::IntoDeg;

/// One solved straight weldment segment `(entity_id, start, end)` lowered from a [`Sketch3D`].
pub type SolvedWeldLine = (usize, [f64; 3], [f64; 3]);

/// Typed error returned when a DSL `Sketch3D` fails validation or solving before lowering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sketch3DDesignError {
    pub feature: String,
    pub message: String,
}

impl Sketch3DDesignError {
    pub fn new(feature: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            feature: feature.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Sketch3DDesignError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "3D sketch `{}`: {}", self.feature, self.message)
    }
}

impl std::error::Error for Sketch3DDesignError {}

/// Typed handle referencing a `Sketch3D` feature inside a [`Part`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sketch3DRef {
    id: String,
}

impl Sketch3DRef {
    /// Construct a typed reference to a `Sketch3D` feature by local or qualified ID.
    pub fn new(id: impl Into<String>) -> Self {
        Self { id: id.into() }
    }

    /// Feature identifier.
    pub fn id(&self) -> &str {
        &self.id
    }
}

impl AsRef<str> for Sketch3DRef {
    fn as_ref(&self) -> &str {
        &self.id
    }
}

impl IntoSweepPath for Sketch3DRef {
    fn into_sweep_path(self) -> SweepSpineInput {
        SweepSpineInput::Sketch3D(self.id)
    }
}

impl IntoSweepPath for &Sketch3DRef {
    fn into_sweep_path(self) -> SweepSpineInput {
        SweepSpineInput::Sketch3D(self.id.clone())
    }
}

/// One curve construction step recorded on a fluent [`Sketch3D`] builder.
#[derive(Clone, Debug, PartialEq)]
pub enum Sketch3DEntityOp {
    Line(Sketch3DAddLineParams),
    Arc(Sketch3DAddArcParams),
    Spline(Sketch3DAddSplineParams),
}

/// Fluent Rust DSL builder for a constrained 3D sketch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sketch3D {
    pub(crate) name: Option<String>,
    pub(crate) points: Vec<[f64; 3]>,
    pub(crate) entity_ops: Vec<Sketch3DEntityOp>,
    pub(crate) constraints: Vec<Sketch3DConstraintSpec>,
}

impl Sketch3D {
    /// Start an empty constrained 3D sketch.
    pub fn new() -> Self {
        Self::default()
    }

    /// Give this 3D sketch an optional display name.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Seed an initial 3D point coordinate (assigned the next sequential `0`-based point ID).
    pub fn point(mut self, coords: [f64; 3]) -> Self {
        self.points.push(coords);
        self
    }

    /// Seed multiple initial 3D points in order.
    pub fn points(mut self, pts: impl IntoIterator<Item = [f64; 3]>) -> Self {
        self.points.extend(pts);
        self
    }

    /// Add a 3D straight line segment between existing point IDs `start_id` and `end_id`.
    pub fn line_3d(mut self, start_id: usize, end_id: usize) -> Self {
        self.entity_ops
            .push(Sketch3DEntityOp::Line(Sketch3DAddLineParams {
                id: String::new(),
                start: None,
                end: None,
                start_id: Some(start_id),
                end_id: Some(end_id),
            }));
        self
    }

    /// Add a 3D straight line segment allocating new start and end points.
    pub fn line_3d_pts(mut self, start: [f64; 3], end: [f64; 3]) -> Self {
        self.entity_ops
            .push(Sketch3DEntityOp::Line(Sketch3DAddLineParams {
                id: String::new(),
                start: Some(start),
                end: Some(end),
                start_id: None,
                end_id: None,
            }));
        self
    }

    /// Add a 3D straight line starting at an existing point ID and ending at new coordinates.
    pub fn line_3d_from(mut self, start_id: usize, end: [f64; 3]) -> Self {
        self.entity_ops
            .push(Sketch3DEntityOp::Line(Sketch3DAddLineParams {
                id: String::new(),
                start: None,
                end: Some(end),
                start_id: Some(start_id),
                end_id: None,
            }));
        self
    }

    /// Add a 3-point 3D circular arc referencing existing point IDs `(start_id, mid_id, end_id)`.
    pub fn arc_3d(mut self, start_id: usize, mid_id: usize, end_id: usize) -> Self {
        self.entity_ops
            .push(Sketch3DEntityOp::Arc(Sketch3DAddArcParams {
                id: String::new(),
                start: None,
                mid: None,
                end: None,
                start_id: Some(start_id),
                mid_id: Some(mid_id),
                end_id: Some(end_id),
            }));
        self
    }

    /// Add a 3-point 3D circular arc allocating new points.
    pub fn arc_3d_pts(mut self, start: [f64; 3], mid: [f64; 3], end: [f64; 3]) -> Self {
        self.entity_ops
            .push(Sketch3DEntityOp::Arc(Sketch3DAddArcParams {
                id: String::new(),
                start: Some(start),
                mid: Some(mid),
                end: Some(end),
                start_id: None,
                mid_id: None,
                end_id: None,
            }));
        self
    }

    /// Add a 3-point 3D circular arc starting at existing `start_id` through new `mid` and `end`.
    pub fn arc_3d_from(mut self, start_id: usize, mid: [f64; 3], end: [f64; 3]) -> Self {
        self.entity_ops
            .push(Sketch3DEntityOp::Arc(Sketch3DAddArcParams {
                id: String::new(),
                start: None,
                mid: Some(mid),
                end: Some(end),
                start_id: Some(start_id),
                mid_id: None,
                end_id: None,
            }));
        self
    }

    /// Add an open 3D B-spline curve through existing control point IDs with polynomial `degree`.
    pub fn spline_3d(mut self, point_ids: impl IntoIterator<Item = usize>, degree: usize) -> Self {
        self.entity_ops
            .push(Sketch3DEntityOp::Spline(Sketch3DAddSplineParams {
                id: String::new(),
                points: None,
                point_ids: Some(point_ids.into_iter().collect()),
                start_id: None,
                end_id: None,
                degree: Some(degree),
                closed: false,
            }));
        self
    }

    /// Add a closed 3D B-spline curve through existing control point IDs with polynomial `degree`.
    pub fn spline_3d_closed(
        mut self,
        point_ids: impl IntoIterator<Item = usize>,
        degree: usize,
    ) -> Self {
        self.entity_ops
            .push(Sketch3DEntityOp::Spline(Sketch3DAddSplineParams {
                id: String::new(),
                points: None,
                point_ids: Some(point_ids.into_iter().collect()),
                start_id: None,
                end_id: None,
                degree: Some(degree),
                closed: true,
            }));
        self
    }

    /// Add an open 3D B-spline allocating inline control points.
    pub fn spline_3d_pts(
        mut self,
        points: impl IntoIterator<Item = [f64; 3]>,
        degree: usize,
    ) -> Self {
        self.entity_ops
            .push(Sketch3DEntityOp::Spline(Sketch3DAddSplineParams {
                id: String::new(),
                points: Some(points.into_iter().collect()),
                point_ids: None,
                start_id: None,
                end_id: None,
                degree: Some(degree),
                closed: false,
            }));
        self
    }

    /// Append a raw [`Sketch3DAddLineParams`] step (used for lossless lifting).
    pub fn add_line_params(mut self, params: Sketch3DAddLineParams) -> Self {
        self.entity_ops.push(Sketch3DEntityOp::Line(params));
        self
    }

    /// Append a raw [`Sketch3DAddArcParams`] step (used for lossless lifting).
    pub fn add_arc_params(mut self, params: Sketch3DAddArcParams) -> Self {
        self.entity_ops.push(Sketch3DEntityOp::Arc(params));
        self
    }

    /// Append a raw [`Sketch3DAddSplineParams`] step (used for lossless lifting).
    pub fn add_spline_params(mut self, params: Sketch3DAddSplineParams) -> Self {
        self.entity_ops.push(Sketch3DEntityOp::Spline(params));
        self
    }

    /// Pin `point` to world coordinates `target`.
    pub fn fixed(mut self, point: usize, target: [f64; 3]) -> Self {
        self.constraints
            .push(Sketch3DConstraintSpec::Fixed { point, target });
        self
    }

    /// Make points `a` and `b` coincident in 3D.
    pub fn coincident(mut self, a: usize, b: usize) -> Self {
        self.constraints
            .push(Sketch3DConstraintSpec::Coincident { a, b });
        self
    }

    /// Align `line` entity along 3D `axis`.
    pub fn along_axis(mut self, line: usize, axis: Axis3D) -> Self {
        self.constraints
            .push(Sketch3DConstraintSpec::AlongAxis { line, axis });
        self
    }

    /// Enforce positive Euclidean distance between points `a` and `b`.
    pub fn distance(mut self, a: usize, b: usize, value: impl IntoMm) -> Self {
        self.constraints.push(Sketch3DConstraintSpec::Distance {
            a,
            b,
            value: value.into_mm(),
        });
        self
    }

    /// Enforce parallel directions between entities `a` and `b`.
    pub fn parallel(mut self, a: usize, b: usize) -> Self {
        self.constraints
            .push(Sketch3DConstraintSpec::Parallel { a, b });
        self
    }

    /// Enforce perpendicular directions between entities `a` and `b`.
    pub fn perpendicular(mut self, a: usize, b: usize) -> Self {
        self.constraints
            .push(Sketch3DConstraintSpec::Perpendicular { a, b });
        self
    }

    /// Enforce smooth tangency between entities `a` and `b` at point `at`.
    pub fn tangent(mut self, a: usize, b: usize, at: usize) -> Self {
        self.constraints
            .push(Sketch3DConstraintSpec::Tangent { a, b, at });
        self
    }

    /// Enforce equal curve lengths between entities `a` and `b`.
    pub fn equal_length(mut self, a: usize, b: usize) -> Self {
        self.constraints
            .push(Sketch3DConstraintSpec::EqualLength { a, b });
        self
    }

    /// Constrain `point` to lie on `plane`.
    pub fn on_plane(mut self, point: usize, plane: impl IntoPlaneRef) -> Self {
        self.constraints.push(Sketch3DConstraintSpec::OnPlane {
            point,
            plane: plane.into_plane_ref(),
        });
        self
    }

    /// Constrain the unsigned angle in degrees `(0, 180)` between entities `a` and `b`.
    pub fn angle(mut self, a: usize, b: usize, degrees: impl IntoDeg) -> Self {
        self.constraints.push(Sketch3DConstraintSpec::Angle {
            a,
            b,
            degrees: degrees.into_deg(),
        });
        self
    }

    /// Append a typed [`Sketch3DConstraintSpec`].
    pub fn constrain_spec(mut self, spec: Sketch3DConstraintSpec) -> Self {
        self.constraints.push(spec);
        self
    }

    /// Validate all entities and constraints against this sketch without lowering, refusing
    /// undeclared point/entity IDs, non-positive distances, out-of-range angles, or collinear arcs.
    pub fn try_build_model(
        &self,
        feature: &str,
        datum_planes: &BTreeMap<String, Plane>,
    ) -> Result<ModelSketch3D, Sketch3DDesignError> {
        let mut sk = ModelSketch3D::new();
        for &pt in &self.points {
            sk.add_point(Point3::new(pt[0], pt[1], pt[2]))
                .map_err(|e| Sketch3DDesignError::new(feature, e.to_string()))?;
        }
        for op in &self.entity_ops {
            match op {
                Sketch3DEntityOp::Line(p) => {
                    let mut validated = p.clone();
                    validated.id = feature.to_owned();
                    validated
                        .validate()
                        .map_err(|e| Sketch3DDesignError::new(feature, e))?;
                    let s = resolve_or_add_point(&mut sk, p.start, p.start_id, 1.0)
                        .map_err(|e| Sketch3DDesignError::new(feature, e))?;
                    let e = resolve_or_add_point(&mut sk, p.end, p.end_id, 1.0)
                        .map_err(|e| Sketch3DDesignError::new(feature, e))?;
                    sk.add_line(s, e)
                        .map_err(|e| Sketch3DDesignError::new(feature, e.to_string()))?;
                }
                Sketch3DEntityOp::Arc(p) => {
                    let mut validated = p.clone();
                    validated.id = feature.to_owned();
                    validated
                        .validate()
                        .map_err(|e| Sketch3DDesignError::new(feature, e))?;
                    let s = resolve_or_add_point(&mut sk, p.start, p.start_id, 1.0)
                        .map_err(|e| Sketch3DDesignError::new(feature, e))?;
                    let m = resolve_or_add_point(&mut sk, p.mid, p.mid_id, 1.0)
                        .map_err(|e| Sketch3DDesignError::new(feature, e))?;
                    let e = resolve_or_add_point(&mut sk, p.end, p.end_id, 1.0)
                        .map_err(|e| Sketch3DDesignError::new(feature, e))?;
                    sk.add_arc(s, m, e)
                        .map_err(|e| Sketch3DDesignError::new(feature, e.to_string()))?;
                }
                Sketch3DEntityOp::Spline(p) => {
                    let mut validated = p.clone();
                    validated.id = feature.to_owned();
                    validated
                        .validate()
                        .map_err(|e| Sketch3DDesignError::new(feature, e))?;
                    let ids = resolve_or_add_spline_points(&mut sk, p, 1.0)
                        .map_err(|e| Sketch3DDesignError::new(feature, e))?;
                    let degree = p.degree.unwrap_or_else(|| (ids.len() - 1).min(3));
                    sk.add_spline(ids, degree, p.closed)
                        .map_err(|e| Sketch3DDesignError::new(feature, e.to_string()))?;
                }
            }
        }
        for spec in &self.constraints {
            spec.validate()
                .map_err(|e| Sketch3DDesignError::new(feature, e))?;
            let model_c = constraint_spec_to_model(spec, datum_planes, 1.0)
                .map_err(|e| Sketch3DDesignError::new(feature, e))?;
            sk.add_constraint(model_c)
                .map_err(|e| Sketch3DDesignError::new(feature, e.to_string()))?;
        }
        sk.validate()
            .map_err(|e| Sketch3DDesignError::new(feature, e.to_string()))?;
        Ok(sk)
    }

    /// Validate and solve this 3D sketch via `SketchSystem3`, refusing inconsistent constraints.
    pub fn try_solve(
        &self,
        feature: &str,
        datum_planes: &BTreeMap<String, Plane>,
    ) -> Result<ModelSketch3D, Sketch3DDesignError> {
        let mut sk = self.try_build_model(feature, datum_planes)?;
        if !sk.constraints.is_empty() {
            let report = SketchSystem3::solve_sketch3d(&mut sk, &SolveOptions::default())
                .map_err(|e| Sketch3DDesignError::new(feature, e.to_string()))?;
            if let ConstraintStatus::Inconsistent {
                residual,
                conflicting_constraints,
            } = report.status
            {
                return Err(Sketch3DDesignError::new(
                    feature,
                    format!(
                        "inconsistent 3D sketch constraints {:?} (residual {residual:.3e})",
                        conflicting_constraints
                    ),
                ));
            }
        }
        Ok(sk)
    }

    /// Lower this `Sketch3D` into portable `.cadio` program [`Record`]s (validating upfront).
    pub fn lower_records(&self, qualified_id: &str) -> Result<Vec<Record>, Sketch3DDesignError> {
        self.try_build_model(qualified_id, &BTreeMap::new())?;
        let mut records = Vec::with_capacity(
            1 + self.entity_ops.len() + usize::from(!self.constraints.is_empty()),
        );
        let create = CreateSketch3DParams {
            name: self.name.clone(),
            points: self.points.clone(),
            unit: None,
        };
        records.push(Record::new(
            qualified_id.to_owned(),
            CREATE_SKETCH_3D,
            serde_json::to_value(create).unwrap_or(Value::Null),
        ));
        for (idx, op) in self.entity_ops.iter().enumerate() {
            let rec_id = format!("{qualified_id}#e{idx}");
            let (cmd, val) = match op {
                Sketch3DEntityOp::Line(p) => {
                    let mut out = p.clone();
                    out.id = qualified_id.to_owned();
                    (
                        SKETCH3D_ADD_LINE,
                        serde_json::to_value(out).unwrap_or(Value::Null),
                    )
                }
                Sketch3DEntityOp::Arc(p) => {
                    let mut out = p.clone();
                    out.id = qualified_id.to_owned();
                    (
                        SKETCH3D_ADD_ARC,
                        serde_json::to_value(out).unwrap_or(Value::Null),
                    )
                }
                Sketch3DEntityOp::Spline(p) => {
                    let mut out = p.clone();
                    out.id = qualified_id.to_owned();
                    (
                        SKETCH3D_ADD_SPLINE,
                        serde_json::to_value(out).unwrap_or(Value::Null),
                    )
                }
            };
            records.push(Record::new(rec_id, cmd, val));
        }
        if !self.constraints.is_empty() {
            let c_params = Sketch3DConstrainParams {
                id: qualified_id.to_owned(),
                constraint: None,
                constraints: self.constraints.clone(),
            };
            records.push(Record::new(
                format!("{qualified_id}#c"),
                SKETCH3D_CONSTRAIN,
                serde_json::to_value(c_params).unwrap_or(Value::Null),
            ));
        }
        Ok(records)
    }

    /// Lower the solved straight-line segments of this `Sketch3D` for spatial weldment framing.
    pub fn solved_weldment_lines(
        &self,
        feature: &str,
    ) -> Result<Vec<SolvedWeldLine>, Sketch3DDesignError> {
        let solved = self.try_solve(feature, &BTreeMap::new())?;
        let segs = lower_sketch3d_weldment_segments(&solved, Tolerance::default())
            .map_err(|e| Sketch3DDesignError::new(feature, e.to_string()))?;
        let lines: Vec<SolvedWeldLine> = segs
            .into_iter()
            .filter(|s| s.is_line)
            .map(|s| {
                (
                    s.entity_id,
                    [s.start.x, s.start.y, s.start.z],
                    [s.end.x, s.end.y, s.end.z],
                )
            })
            .collect();
        if lines.is_empty() {
            return Err(Sketch3DDesignError::new(
                feature,
                "3D sketch has no Line3D segments for weldment framing",
            ));
        }
        Ok(lines)
    }
}

/// Apply one persisted 3D sketch command (`doc.create_sketch_3d`, `sketch3d.add_*`,
/// `sketch3d.constrain`) into an in-memory map of [`ModelSketch3D`] instances.
pub fn apply_sketch3d_command(
    sketches: &mut BTreeMap<String, ModelSketch3D>,
    datum_planes: &BTreeMap<String, Plane>,
    part_name: &str,
    command: &str,
    record_id: &str,
    params: &Value,
) -> Result<String, String> {
    match command {
        CREATE_SKETCH_3D => {
            let p: CreateSketch3DParams =
                serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
            p.validate()?;
            let scale = cadio_model::Unit::Millimetre.length_scale_from(p.unit.as_deref())?;
            let mut sk = ModelSketch3D::new();
            for pt in p.points {
                sk.add_point(Point3::new(pt[0] * scale, pt[1] * scale, pt[2] * scale))
                    .map_err(|e| e.to_string())?;
            }
            sketches.insert(record_id.to_owned(), sk);
            Ok(record_id.to_owned())
        }
        SKETCH3D_ADD_LINE => {
            let p: Sketch3DAddLineParams =
                serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
            p.validate()?;
            let key = resolve_sketch3d_key(sketches, part_name, &p.id)?;
            let sk = sketches
                .get_mut(&key)
                .ok_or_else(|| format!("unknown 3D sketch `{}`", p.id))?;
            let mut trial = sk.clone();
            let s = resolve_or_add_point(&mut trial, p.start, p.start_id, 1.0)?;
            let e = resolve_or_add_point(&mut trial, p.end, p.end_id, 1.0)?;
            trial.add_line(s, e).map_err(|err| err.to_string())?;
            *sk = trial;
            Ok(key)
        }
        SKETCH3D_ADD_ARC => {
            let p: Sketch3DAddArcParams =
                serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
            p.validate()?;
            let key = resolve_sketch3d_key(sketches, part_name, &p.id)?;
            let sk = sketches
                .get_mut(&key)
                .ok_or_else(|| format!("unknown 3D sketch `{}`", p.id))?;
            let mut trial = sk.clone();
            let s = resolve_or_add_point(&mut trial, p.start, p.start_id, 1.0)?;
            let m = resolve_or_add_point(&mut trial, p.mid, p.mid_id, 1.0)?;
            let e = resolve_or_add_point(&mut trial, p.end, p.end_id, 1.0)?;
            trial.add_arc(s, m, e).map_err(|err| err.to_string())?;
            *sk = trial;
            Ok(key)
        }
        SKETCH3D_ADD_SPLINE => {
            let p: Sketch3DAddSplineParams =
                serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
            p.validate()?;
            let key = resolve_sketch3d_key(sketches, part_name, &p.id)?;
            let sk = sketches
                .get_mut(&key)
                .ok_or_else(|| format!("unknown 3D sketch `{}`", p.id))?;
            let mut trial = sk.clone();
            let ids = resolve_or_add_spline_points(&mut trial, &p, 1.0)?;
            let degree = p.degree.unwrap_or_else(|| (ids.len() - 1).min(3));
            trial
                .add_spline(ids, degree, p.closed)
                .map_err(|err| err.to_string())?;
            *sk = trial;
            Ok(key)
        }
        SKETCH3D_CONSTRAIN => {
            let p: Sketch3DConstrainParams =
                serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
            p.validate()?;
            let key = resolve_sketch3d_key(sketches, part_name, &p.id)?;
            let sk = sketches
                .get_mut(&key)
                .ok_or_else(|| format!("unknown 3D sketch `{}`", p.id))?;
            let mut trial = sk.clone();
            for spec in p.all_constraints() {
                let model_c = constraint_spec_to_model(spec, datum_planes, 1.0)?;
                trial
                    .add_constraint(model_c)
                    .map_err(|err| err.to_string())?;
            }
            let report = SketchSystem3::solve_sketch3d(&mut trial, &SolveOptions::default())
                .map_err(|err| err.to_string())?;
            if let ConstraintStatus::Inconsistent {
                residual,
                conflicting_constraints,
            } = report.status
            {
                return Err(format!(
                    "3D sketch `{}` has inconsistent constraints {:?} (residual {residual:.3e})",
                    p.id, conflicting_constraints
                ));
            }
            *sk = trial;
            Ok(key)
        }
        other => Err(format!("`{other}` is not a 3D sketch command")),
    }
}

fn resolve_sketch3d_key(
    sketches: &BTreeMap<String, ModelSketch3D>,
    part_name: &str,
    raw: &str,
) -> Result<String, String> {
    if sketches.contains_key(raw) {
        return Ok(raw.to_owned());
    }
    let qualified = format!("{part_name}/{raw}");
    if sketches.contains_key(&qualified) {
        return Ok(qualified);
    }
    Err(format!("unknown 3D sketch `{raw}`"))
}

pub(crate) fn resolve_or_add_point(
    sk: &mut ModelSketch3D,
    coords: Option<[f64; 3]>,
    point_id: Option<usize>,
    scale: f64,
) -> Result<usize, String> {
    match (coords, point_id) {
        (Some(c), None) => sk
            .add_point(Point3::new(c[0] * scale, c[1] * scale, c[2] * scale))
            .map_err(|e| e.to_string()),
        (None, Some(id)) => {
            sk.point(id).map_err(|e| e.to_string())?;
            Ok(id)
        }
        _ => Err("point reference must supply either coordinates or point ID".to_owned()),
    }
}

pub(crate) fn resolve_or_add_spline_points(
    sk: &mut ModelSketch3D,
    p: &Sketch3DAddSplineParams,
    scale: f64,
) -> Result<Vec<usize>, String> {
    if let Some(ids) = &p.point_ids {
        for &id in ids {
            sk.point(id).map_err(|e| e.to_string())?;
        }
        return Ok(ids.clone());
    }
    let pts = p
        .points
        .as_ref()
        .ok_or_else(|| "spline requires `points` or `point_ids`".to_owned())?;
    let mut ids = Vec::with_capacity(
        pts.len() + usize::from(p.start_id.is_some()) + usize::from(p.end_id.is_some()),
    );
    if let Some(sid) = p.start_id {
        sk.point(sid).map_err(|e| e.to_string())?;
        ids.push(sid);
    }
    for pt in pts {
        let pid = sk
            .add_point(Point3::new(pt[0] * scale, pt[1] * scale, pt[2] * scale))
            .map_err(|e| e.to_string())?;
        ids.push(pid);
    }
    if let Some(eid) = p.end_id {
        sk.point(eid).map_err(|e| e.to_string())?;
        ids.push(eid);
    }
    Ok(ids)
}

/// Resolve a [`Sketch3DConstraintSpec`] to a [`Sketch3DConstraint`] against named/datum planes.
pub fn constraint_spec_to_model(
    spec: &Sketch3DConstraintSpec,
    datum_planes: &BTreeMap<String, Plane>,
    scale: f64,
) -> Result<Sketch3DConstraint, String> {
    Ok(match spec {
        Sketch3DConstraintSpec::Fixed { point, target } => Sketch3DConstraint::Fixed {
            point: *point,
            target: Point3::new(target[0] * scale, target[1] * scale, target[2] * scale),
        },
        Sketch3DConstraintSpec::Coincident { a, b } => {
            Sketch3DConstraint::Coincident { a: *a, b: *b }
        }
        Sketch3DConstraintSpec::AlongAxis { line, axis } => Sketch3DConstraint::AlongAxis {
            line: *line,
            axis: *axis,
        },
        Sketch3DConstraintSpec::Distance { a, b, value } => Sketch3DConstraint::Distance {
            a: *a,
            b: *b,
            value: value * scale,
        },
        Sketch3DConstraintSpec::Parallel { a, b } => Sketch3DConstraint::Parallel { a: *a, b: *b },
        Sketch3DConstraintSpec::Perpendicular { a, b } => {
            Sketch3DConstraint::Perpendicular { a: *a, b: *b }
        }
        Sketch3DConstraintSpec::Tangent { a, b, at } => Sketch3DConstraint::Tangent {
            a: *a,
            b: *b,
            at: *at,
        },
        Sketch3DConstraintSpec::EqualLength { a, b } => {
            Sketch3DConstraint::EqualLength { a: *a, b: *b }
        }
        Sketch3DConstraintSpec::OnPlane { point, plane } => {
            let resolved = resolve_plane_ref(plane, datum_planes, scale)?;
            Sketch3DConstraint::OnPlane {
                point: *point,
                plane: resolved,
            }
        }
        Sketch3DConstraintSpec::Angle { a, b, degrees } => Sketch3DConstraint::Angle {
            a: *a,
            b: *b,
            degrees: *degrees,
        },
    })
}

fn resolve_plane_ref(
    plane_ref: &PlaneRef,
    datum_planes: &BTreeMap<String, Plane>,
    scale: f64,
) -> Result<Plane, String> {
    match plane_ref {
        PlaneRef::Named(word) => match word.trim().to_ascii_lowercase().as_str() {
            "xy" => Ok(Plane::xy()),
            "xz" => Ok(Plane::new(
                Point3::new(0.0, 0.0, 0.0),
                Vector3::new(0.0, 1.0, 0.0),
                Vector3::new(1.0, 0.0, 0.0),
            )),
            "yz" => Ok(Plane::new(
                Point3::new(0.0, 0.0, 0.0),
                Vector3::new(1.0, 0.0, 0.0),
                Vector3::new(0.0, 1.0, 0.0),
            )),
            _ => datum_planes
                .get(word)
                .copied()
                .ok_or_else(|| format!("unknown plane `{word}` in 3D sketch OnPlane constraint")),
        },
        PlaneRef::Explicit(explicit) => {
            let normal = Vector3::new(explicit.normal[0], explicit.normal[1], explicit.normal[2])
                .normalized()
                .ok_or_else(|| "explicit plane normal must be finite and non-zero".to_owned())?;
            let x_axis = explicit
                .x_axis
                .map(|v| Vector3::new(v[0], v[1], v[2]))
                .unwrap_or_else(|| cadio_model::CurveDef::basis(normal).0);
            Ok(Plane::new(
                Point3::new(
                    explicit.origin[0] * scale,
                    explicit.origin[1] * scale,
                    explicit.origin[2] * scale,
                ),
                normal,
                x_axis,
            ))
        }
    }
}

impl Part {
    /// Add a constrained 3D sketch feature to this part, refusing invalid constraints upfront.
    #[track_caller]
    pub fn try_sketch_3d(
        mut self,
        id: &str,
        sketch: Sketch3D,
    ) -> Result<Self, Sketch3DDesignError> {
        let qualified = self.resolve_qualified(id);
        let records = sketch.lower_records(&qualified)?;
        for (idx, rec) in records.into_iter().enumerate() {
            let local_id = if idx == 0 {
                id.to_owned()
            } else {
                rec.id
                    .split_once('/')
                    .map(|(_, feat)| feat.to_owned())
                    .unwrap_or(rec.id)
            };
            let target = if idx == 0 {
                None
            } else {
                Some(qualified.clone())
            };
            self = self
                .push_sketch3d_record(&local_id, &rec.command, rec.params, target)
                .map_err(|e| Sketch3DDesignError::new(id, e.to_string()))?;
        }
        Ok(self)
    }

    /// Add a constrained 3D sketch feature to this part (panics with typed diagnostic on invalid sketch).
    #[track_caller]
    pub fn sketch_3d(self, id: &str, sketch: Sketch3D) -> Self {
        self.try_sketch_3d(id, sketch)
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// Sweep a hollow circular tube (`outer_radius`, `inner_radius`) along any [`IntoSweepPath`]
    /// (including a [`Sketch3DRef`] or [`cadio_model::commands::SweepCurve`]).
    #[track_caller]
    pub fn sweep_hollow_tube(
        self,
        id: &str,
        outer_radius: impl IntoMm,
        inner_radius: impl IntoMm,
        spine: impl IntoSweepPath,
    ) -> Self {
        self.sweep_with(
            id,
            crate::outline::Profile::annulus(outer_radius, inner_radius),
            spine,
            SweepOptions::default(),
        )
    }
}
