//! Session operations, read-only observation, and 3D viewport overlay preparation for
//! Constrained 3D Sketch (`doc.create_sketch_3d`, `sketch3d.add_line`, `sketch3d.add_arc`,
//! `sketch3d.add_spline`, `sketch3d.constrain`, `observe.sketch_3d`).

use std::collections::BTreeMap;

use cadio_kernel::constraint::{
    ConstraintStatus, SketchSystem3, SolveOptions, summary_from_report,
};
use cadio_kernel::sketch3d_wire::{entity_to_curve_def, lower_sketch3d_spine};
use cadio_model::commands::{
    CREATE_SKETCH_3D, CreateSketch3DParams, PlaneRef, Sketch3DAddArcParams, Sketch3DAddLineParams,
    Sketch3DAddSplineParams, Sketch3DConstrainParams, Sketch3DConstraintSpec, validate_record,
};
use cadio_model::{
    Axis3D, Plane, Point3, Sketch3D, Sketch3DConstraint, Sketch3DEntity, Sketch3DSolveStatus,
    Tolerance, Vector3,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Feature, Placement, Recipe, Session};

/// One solved 3D vertex reported by `observe.sketch_3d`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sketch3DPointObservation {
    pub id: usize,
    pub point: [f64; 3],
}

/// One spatial curve entity reported by `observe.sketch_3d`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sketch3DEntityObservation {
    pub id: usize,
    pub kind: String,
    pub point_ids: Vec<usize>,
    pub start: [f64; 3],
    pub end: [f64; 3],
    pub length_mm: f64,
}

/// Read-only diagnostic and solved geometry report returned by `observe.sketch_3d`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sketch3DObservation {
    pub id: String,
    pub name: String,
    pub points: Vec<Sketch3DPointObservation>,
    pub entities: Vec<Sketch3DEntityObservation>,
    pub constraint_count: usize,
    pub status: Sketch3DSolveStatus,
    pub dof: usize,
    pub rank: usize,
    pub residual: f64,
    pub iterations: usize,
    #[serde(default)]
    pub redundant_constraints: Vec<usize>,
    #[serde(default)]
    pub conflicting_constraints: Vec<usize>,
    pub chain_connected: bool,
    pub total_length_mm: f64,
}

/// Typed reply returned by `sketch3d.add_line`, `sketch3d.add_arc`, and `sketch3d.add_spline`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sketch3DAddResult {
    pub id: String,
    pub entity_id: usize,
    pub kind: String,
    pub point_ids: Vec<usize>,
    pub point_count: usize,
    pub entity_count: usize,
}

/// Typed reply returned by `sketch3d.constrain`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sketch3DConstrainResult {
    pub id: String,
    pub constraint_count: usize,
    pub status: Sketch3DSolveStatus,
    pub dof: usize,
    pub rank: usize,
    pub residual: f64,
    pub iterations: usize,
    #[serde(default)]
    pub redundant_constraints: Vec<usize>,
}

/// Display kind for a 3D constraint glyph rendered by `gpu/sketch3d_overlay.rs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sketch3DGlyphKind {
    Fixed,
    Axis,
    Tangent,
    Plane,
    Distance,
}

/// One sampled 3D sketch curve polyline ready for GPU line-list upload.
#[derive(Clone, Debug, PartialEq)]
pub struct Sketch3DOverlayCurve {
    pub sketch_id: String,
    pub entity_id: usize,
    pub kind: String,
    pub points: Vec<[f32; 3]>,
}

/// One 3D constraint glyph marker placed on a solved 3D sketch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sketch3DConstraintGlyph {
    pub position: [f32; 3],
    pub direction: [f32; 3],
    pub kind: Sketch3DGlyphKind,
}

/// Immutable display-only snapshot of all active 3D sketches for `gpu/sketch3d_overlay.rs`.
#[derive(Clone, Debug, PartialEq)]
pub struct Sketch3DOverlay {
    pub document_revision: u64,
    pub curves: Vec<Sketch3DOverlayCurve>,
    pub nodes: Vec<[f32; 3]>,
    pub glyphs: Vec<Sketch3DConstraintGlyph>,
}

impl Session {
    /// Create a named constrained 3D sketch container in one undoable step.
    pub fn create_sketch_3d(&mut self, params: &CreateSketch3DParams) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        validate_record(CREATE_SKETCH_3D, &params_value)?;
        let scale = self.unit().length_scale_from(params.unit.as_deref())?;
        let mut sketch = Sketch3D::new();
        for pt in &params.points {
            sketch
                .add_point(Point3::new(pt[0] * scale, pt[1] * scale, pt[2] * scale))
                .map_err(|e| e.to_string())?;
        }
        let recipe = Recipe::new(CREATE_SKETCH_3D, params_value);
        self.checkpoint();
        let id = self.take_id();
        let name = params
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Sketch3D {id}"));
        self.document.sketches_3d.insert(id.clone(), sketch);
        self.document.features.push(Feature {
            id,
            name,
            geometry: false,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: 0.0,
            body: None,
            recipe: Some(recipe),
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        self.document
            .features
            .last()
            .cloned()
            .ok_or_else(|| "the 3D sketch feature vanished".to_owned())
    }

    /// Add a 3D straight line segment to an existing `Sketch3D` atomically.
    pub fn sketch3d_add_line(
        &mut self,
        params: &Sketch3DAddLineParams,
    ) -> Result<Sketch3DAddResult, String> {
        params.validate()?;
        let target_id = self.resolve_sketch3d_target(&params.id)?;
        let mut trial = self.require_active_sketch3d(&target_id)?.clone();
        let s = resolve_or_add_point(&mut trial, params.start, params.start_id)?;
        let e = resolve_or_add_point(&mut trial, params.end, params.end_id)?;
        let eid = trial
            .add_line(s, e)
            .map_err(|err| format!("3D sketch `{target_id}`: {err}"))?;
        self.checkpoint();
        self.document.sketches_3d.insert(target_id.clone(), trial);
        self.invalidate_caches();
        let sk = &self.document.sketches_3d[&target_id];
        Ok(Sketch3DAddResult {
            id: target_id,
            entity_id: eid,
            kind: "line3d".to_owned(),
            point_ids: vec![s, e],
            point_count: sk.points.len(),
            entity_count: sk.entities.len(),
        })
    }

    /// Add a 3-point 3D circular arc to an existing `Sketch3D` atomically.
    pub fn sketch3d_add_arc(
        &mut self,
        params: &Sketch3DAddArcParams,
    ) -> Result<Sketch3DAddResult, String> {
        params.validate()?;
        let target_id = self.resolve_sketch3d_target(&params.id)?;
        let mut trial = self.require_active_sketch3d(&target_id)?.clone();
        let s = resolve_or_add_point(&mut trial, params.start, params.start_id)?;
        let m = resolve_or_add_point(&mut trial, params.mid, params.mid_id)?;
        let e = resolve_or_add_point(&mut trial, params.end, params.end_id)?;
        let eid = trial
            .add_arc(s, m, e)
            .map_err(|err| format!("3D sketch `{target_id}`: {err}"))?;
        self.checkpoint();
        self.document.sketches_3d.insert(target_id.clone(), trial);
        self.invalidate_caches();
        let sk = &self.document.sketches_3d[&target_id];
        Ok(Sketch3DAddResult {
            id: target_id,
            entity_id: eid,
            kind: "arc3d".to_owned(),
            point_ids: vec![s, m, e],
            point_count: sk.points.len(),
            entity_count: sk.entities.len(),
        })
    }

    /// Add a 3D B-spline curve to an existing `Sketch3D` atomically.
    pub fn sketch3d_add_spline(
        &mut self,
        params: &Sketch3DAddSplineParams,
    ) -> Result<Sketch3DAddResult, String> {
        params.validate()?;
        let target_id = self.resolve_sketch3d_target(&params.id)?;
        let mut trial = self.require_active_sketch3d(&target_id)?.clone();
        let point_ids = resolve_or_add_spline_points(&mut trial, params)?;
        let degree = params
            .degree
            .unwrap_or_else(|| (point_ids.len() - 1).min(3));
        let eid = trial
            .add_spline(point_ids.clone(), degree, params.closed)
            .map_err(|err| format!("3D sketch `{target_id}`: {err}"))?;
        self.checkpoint();
        self.document.sketches_3d.insert(target_id.clone(), trial);
        self.invalidate_caches();
        let sk = &self.document.sketches_3d[&target_id];
        Ok(Sketch3DAddResult {
            id: target_id,
            entity_id: eid,
            kind: "spline3d".to_owned(),
            point_ids,
            point_count: sk.points.len(),
            entity_count: sk.entities.len(),
        })
    }

    /// Apply and solve one or more 3D geometric constraints atomically.
    ///
    /// Refuses unknown entities, invalid parameters, or inconsistent constraint sets BEFORE
    /// mutating document state or revision.
    pub fn sketch3d_constrain(
        &mut self,
        params: &Sketch3DConstrainParams,
    ) -> Result<Sketch3DConstrainResult, String> {
        params.validate()?;
        let target_id = self.resolve_sketch3d_target(&params.id)?;
        let mut trial = self.require_active_sketch3d(&target_id)?.clone();
        let datum_planes = self.datum_planes_plain_map();

        for spec in params.all_constraints() {
            let model_c = spec_to_model_constraint(spec, &datum_planes)?;
            trial
                .add_constraint(model_c)
                .map_err(|err| format!("3D sketch `{target_id}`: {err}"))?;
        }
        let report = SketchSystem3::solve_sketch3d(&mut trial, &SolveOptions::default())
            .map_err(|err| format!("3D sketch `{target_id}`: {err}"))?;
        if let ConstraintStatus::Inconsistent {
            residual,
            conflicting_constraints,
        } = &report.status
        {
            return Err(format!(
                "3D sketch `{target_id}` constraints are inconsistent (conflicting indices {conflicting_constraints:?}, residual {residual:.3e})"
            ));
        }
        let summary = summary_from_report(&report);
        self.checkpoint();
        self.document.sketches_3d.insert(target_id.clone(), trial);
        self.invalidate_caches();
        let constraint_count = self.document.sketches_3d[&target_id].constraints.len();
        Ok(Sketch3DConstrainResult {
            id: target_id,
            constraint_count,
            status: summary.status,
            dof: summary.dof,
            rank: summary.rank,
            residual: summary.residual,
            iterations: summary.iterations,
            redundant_constraints: summary.redundant_constraints,
        })
    }

    /// Read-only inspection of a `Sketch3D`'s solved coordinates, entities, DOF, rank, and status.
    pub fn observe_sketch_3d(&self, id: Option<&str>) -> Result<Sketch3DObservation, String> {
        let target_id = match id {
            Some(raw) => self.resolve_sketch3d_target(raw)?,
            None => self
                .features()
                .iter()
                .rev()
                .find(|f| !f.suppressed && self.document.sketches_3d.contains_key(&f.id))
                .map(|f| f.id.clone())
                .ok_or_else(|| "no 3D sketch exists in the current document".to_owned())?,
        };
        let sk = self.require_active_sketch3d(&target_id)?;
        let name = self
            .document
            .features
            .iter()
            .find(|f| f.id == target_id)
            .map(|f| f.name.clone())
            .unwrap_or_else(|| target_id.clone());

        let summary = if let Some(last) = &sk.last_solve {
            last.clone()
        } else {
            let mut copy = sk.clone();
            match SketchSystem3::solve_sketch3d(&mut copy, &SolveOptions::default()) {
                Ok(rep) => summary_from_report(&rep),
                Err(_) => cadio_model::Sketch3DSolveSummary {
                    status: Sketch3DSolveStatus::Unsolved,
                    dof: sk.points.len() * 3,
                    rank: 0,
                    residual: 0.0,
                    iterations: 0,
                    redundant_constraints: Vec::new(),
                    conflicting_constraints: Vec::new(),
                },
            }
        };

        let tol = Tolerance::default();
        let points: Vec<Sketch3DPointObservation> = sk
            .points
            .iter()
            .map(|(&pid, &pt)| Sketch3DPointObservation {
                id: pid,
                point: [pt.x, pt.y, pt.z],
            })
            .collect();

        let mut entities = Vec::with_capacity(sk.entities.len());
        let mut total_length_mm = 0.0;
        for (&eid, entity) in &sk.entities {
            let (start, end, length_mm) = match entity_to_curve_def(sk, eid, tol) {
                Ok((curve, len)) => {
                    let s = curve.point_at(0.0);
                    let e = curve.point_at(1.0);
                    ([s.x, s.y, s.z], [e.x, e.y, e.z], len)
                }
                Err(_) => ([0.0; 3], [0.0; 3], 0.0),
            };
            total_length_mm += length_mm;
            entities.push(Sketch3DEntityObservation {
                id: eid,
                kind: entity.kind_name().to_owned(),
                point_ids: entity.referenced_points(),
                start,
                end,
                length_mm,
            });
        }
        let chain_connected = lower_sketch3d_spine(sk, tol).is_ok();

        Ok(Sketch3DObservation {
            id: target_id,
            name,
            points,
            entities,
            constraint_count: sk.constraints.len(),
            status: summary.status,
            dof: summary.dof,
            rank: summary.rank,
            residual: summary.residual,
            iterations: summary.iterations,
            redundant_constraints: summary.redundant_constraints,
            conflicting_constraints: summary.conflicting_constraints,
            chain_connected,
            total_length_mm,
        })
    }

    /// Resolve a live, active [`Sketch3D`] reference for downstream sweep/weldment consumers.
    pub(crate) fn resolve_sketch_3d(&self, id: &str) -> Result<&Sketch3D, String> {
        let target_id = self.resolve_sketch3d_target(id)?;
        self.require_active_sketch3d(&target_id)
    }

    /// Lower a live, active [`Sketch3D`] into a composite 3D `CurveDef` spine for sweeps.
    pub(crate) fn lower_sketch3d_spine_curve(
        &self,
        sketch_id: &str,
    ) -> Result<cadio_model::CurveDef, String> {
        let sk = self.resolve_sketch_3d(sketch_id)?;
        let wire = lower_sketch3d_spine(sk, Tolerance::default())
            .map_err(|err| format!("3D sketch `{sketch_id}` spine invalid: {err}"))?;
        Ok(wire.composite)
    }

    /// Prepare a finite 3D wireframe and constraint-glyph overlay for every active `Sketch3D`.
    pub fn resolve_sketch3d_overlay(&self) -> Option<Sketch3DOverlay> {
        let tol = Tolerance::default();
        let mut curves = Vec::new();
        let mut nodes = Vec::new();
        let mut glyphs = Vec::new();

        for feat in self.features() {
            if feat.suppressed || feat.hidden {
                continue;
            }
            let Some(sk) = self.document.sketches_3d.get(&feat.id) else {
                continue;
            };
            for &pt in sk.points.values() {
                if pt.x.is_finite() && pt.y.is_finite() && pt.z.is_finite() {
                    nodes.push([pt.x as f32, pt.y as f32, pt.z as f32]);
                }
            }
            for (&eid, entity) in &sk.entities {
                let Ok((curve, _)) = entity_to_curve_def(sk, eid, tol) else {
                    continue;
                };
                let steps = match entity {
                    Sketch3DEntity::Line3D { .. } => 1usize,
                    Sketch3DEntity::Arc3D { .. } => 24usize,
                    Sketch3DEntity::Spline3D { .. } => 32usize,
                };
                let mut pts = Vec::with_capacity(steps + 1);
                for i in 0..=steps {
                    let p = curve.point_at(i as f64 / steps as f64);
                    if p.x.is_finite() && p.y.is_finite() && p.z.is_finite() {
                        pts.push([p.x as f32, p.y as f32, p.z as f32]);
                    }
                }
                if pts.len() >= 2 {
                    curves.push(Sketch3DOverlayCurve {
                        sketch_id: feat.id.clone(),
                        entity_id: eid,
                        kind: entity.kind_name().to_owned(),
                        points: pts,
                    });
                }
            }
            for c in &sk.constraints {
                if let Some(glyph) = constraint_glyph(sk, c) {
                    glyphs.push(glyph);
                }
            }
        }

        if curves.is_empty() && nodes.is_empty() {
            None
        } else {
            Some(Sketch3DOverlay {
                document_revision: self.revision(),
                curves,
                nodes,
                glyphs,
            })
        }
    }

    fn resolve_sketch3d_target(&self, raw: &str) -> Result<String, String> {
        let canonical = self.resolve_feature_alias(raw).to_owned();
        if self.document.sketches_3d.contains_key(&canonical) {
            return Ok(canonical);
        }
        if self.document.sketches_3d.contains_key(raw) {
            return Ok(raw.to_owned());
        }
        Err(format!("unknown 3D sketch `{raw}`"))
    }

    fn require_active_sketch3d(&self, id: &str) -> Result<&Sketch3D, String> {
        let active = self
            .features()
            .iter()
            .find(|f| f.id == id)
            .ok_or_else(|| format!("3D sketch `{id}` is rolled back or unknown"))?;
        if active.suppressed {
            return Err(format!("3D sketch `{id}` is suppressed"));
        }
        self.document
            .sketches_3d
            .get(id)
            .ok_or_else(|| format!("feature `{id}` is not a 3D sketch"))
    }

    fn datum_planes_plain_map(&self) -> BTreeMap<String, Plane> {
        let mut out = BTreeMap::new();
        for feat in self.features() {
            if feat.suppressed {
                continue;
            }
            if let Some(super::DatumGeometry::Plane {
                origin,
                normal,
                x_axis,
            }) = &feat.datum
            {
                let plane = Plane::new(
                    Point3::new(origin[0], origin[1], origin[2]),
                    Vector3::new(normal[0], normal[1], normal[2]),
                    Vector3::new(x_axis[0], x_axis[1], x_axis[2]),
                );
                out.insert(feat.id.clone(), plane);
                out.insert(feat.name.clone(), plane);
            }
        }
        out
    }
}

fn resolve_or_add_point(
    sk: &mut Sketch3D,
    coords: Option<[f64; 3]>,
    point_id: Option<usize>,
) -> Result<usize, String> {
    match (coords, point_id) {
        (Some(c), None) => sk
            .add_point(Point3::new(c[0], c[1], c[2]))
            .map_err(|e| e.to_string()),
        (None, Some(id)) => {
            sk.point(id).map_err(|e| e.to_string())?;
            Ok(id)
        }
        _ => Err("endpoint must specify either coordinates or point ID".to_owned()),
    }
}

fn resolve_or_add_spline_points(
    sk: &mut Sketch3D,
    params: &Sketch3DAddSplineParams,
) -> Result<Vec<usize>, String> {
    if let Some(ids) = &params.point_ids {
        for &id in ids {
            sk.point(id).map_err(|e| e.to_string())?;
        }
        return Ok(ids.clone());
    }
    let pts = params
        .points
        .as_ref()
        .ok_or_else(|| "sketch3d.add_spline requires `points` or `point_ids`".to_owned())?;
    let mut ids = Vec::with_capacity(
        pts.len() + usize::from(params.start_id.is_some()) + usize::from(params.end_id.is_some()),
    );
    if let Some(sid) = params.start_id {
        sk.point(sid).map_err(|e| e.to_string())?;
        ids.push(sid);
    }
    for pt in pts {
        let pid = sk
            .add_point(Point3::new(pt[0], pt[1], pt[2]))
            .map_err(|e| e.to_string())?;
        ids.push(pid);
    }
    if let Some(eid) = params.end_id {
        sk.point(eid).map_err(|e| e.to_string())?;
        ids.push(eid);
    }
    Ok(ids)
}

fn spec_to_model_constraint(
    spec: &Sketch3DConstraintSpec,
    datum_planes: &BTreeMap<String, Plane>,
) -> Result<Sketch3DConstraint, String> {
    match spec {
        Sketch3DConstraintSpec::OnPlane { point, plane } => {
            let resolved = match plane {
                PlaneRef::Named(word) => match word.trim().to_ascii_lowercase().as_str() {
                    "xy" => Plane::xy(),
                    "xz" => Plane::new(
                        Point3::new(0.0, 0.0, 0.0),
                        Vector3::new(0.0, 1.0, 0.0),
                        Vector3::new(1.0, 0.0, 0.0),
                    ),
                    "yz" => Plane::new(
                        Point3::new(0.0, 0.0, 0.0),
                        Vector3::new(1.0, 0.0, 0.0),
                        Vector3::new(0.0, 1.0, 0.0),
                    ),
                    _ => *datum_planes
                        .get(word)
                        .ok_or_else(|| format!("unknown plane `{word}`"))?,
                },
                PlaneRef::Explicit(exp) => {
                    let normal = Vector3::new(exp.normal[0], exp.normal[1], exp.normal[2])
                        .normalized()
                        .ok_or_else(|| "explicit plane normal must be non-zero".to_owned())?;
                    let x_axis = exp
                        .x_axis
                        .map(|v| Vector3::new(v[0], v[1], v[2]))
                        .unwrap_or_else(|| cadio_model::CurveDef::basis(normal).0);
                    Plane::new(
                        Point3::new(exp.origin[0], exp.origin[1], exp.origin[2]),
                        normal,
                        x_axis,
                    )
                }
            };
            Ok(Sketch3DConstraint::OnPlane {
                point: *point,
                plane: resolved,
            })
        }
        other => cadio_design::sketch3d::constraint_spec_to_model(other, datum_planes, 1.0),
    }
}

fn constraint_glyph(sk: &Sketch3D, c: &Sketch3DConstraint) -> Option<Sketch3DConstraintGlyph> {
    let to_f32 = |p: Point3| [p.x as f32, p.y as f32, p.z as f32];
    match c {
        Sketch3DConstraint::Fixed { point, .. } => {
            let p = sk.point(*point).ok()?;
            Some(Sketch3DConstraintGlyph {
                position: to_f32(p),
                direction: [0.0, 0.0, 1.0],
                kind: Sketch3DGlyphKind::Fixed,
            })
        }
        Sketch3DConstraint::AlongAxis { line, axis } => {
            let Sketch3DEntity::Line3D { start, end } = sk.entities.get(line)? else {
                return None;
            };
            let mid = sk.point(*start).ok()?.midpoint(sk.point(*end).ok()?);
            let dir = axis.unit_vector().unwrap_or(match axis {
                Axis3D::X => Vector3::new(1.0, 0.0, 0.0),
                Axis3D::Y => Vector3::new(0.0, 1.0, 0.0),
                _ => Vector3::new(0.0, 0.0, 1.0),
            });
            Some(Sketch3DConstraintGlyph {
                position: to_f32(mid),
                direction: [dir.x as f32, dir.y as f32, dir.z as f32],
                kind: Sketch3DGlyphKind::Axis,
            })
        }
        Sketch3DConstraint::Tangent { at, .. } => {
            let p = sk.point(*at).ok()?;
            Some(Sketch3DConstraintGlyph {
                position: to_f32(p),
                direction: [1.0, 0.0, 0.0],
                kind: Sketch3DGlyphKind::Tangent,
            })
        }
        Sketch3DConstraint::OnPlane { point, plane } => {
            let p = sk.point(*point).ok()?;
            Some(Sketch3DConstraintGlyph {
                position: to_f32(p),
                direction: [
                    plane.normal.x as f32,
                    plane.normal.y as f32,
                    plane.normal.z as f32,
                ],
                kind: Sketch3DGlyphKind::Plane,
            })
        }
        Sketch3DConstraint::Distance { a, b, .. } => {
            let pa = sk.point(*a).ok()?;
            let pb = sk.point(*b).ok()?;
            let mid = pa.midpoint(pb);
            let dir = (pb - pa)
                .normalized()
                .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
            Some(Sketch3DConstraintGlyph {
                position: to_f32(mid),
                direction: [dir.x as f32, dir.y as f32, dir.z as f32],
                kind: Sketch3DGlyphKind::Distance,
            })
        }
        _ => None,
    }
}
