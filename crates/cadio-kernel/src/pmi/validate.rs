//! Live B-Rep semantic rule engine and geometric deviation measurement for MBD/PMI.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, DatumFeature, DatumGeometryKind, EntityId, Face, FaceSelector, MaterialCondition,
    PmiAnchor, PmiStandard, Point3, SemanticFeatureControlFrame, SemanticGdtKind, Sense,
    SurfaceDef, SurfaceKindFilter, Vector3,
};
use serde::{Deserialize, Serialize};

use crate::selector::select_faces;
use crate::surface_eval::SurfaceEval;

/// Typed semantic or geometric PMI validation failure kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PmiViolationKind {
    /// Form tolerance (`Flatness`, `Cylindricity`) illegally references a datum.
    ForbiddenDatumOnFormTolerance,
    /// Material condition modifier (`MMC`/`LMC`) is forbidden on a form tolerance.
    InvalidMaterialModifier,
    /// Material condition modifier (`MMC`/`LMC`) requires a feature of size (not a single plane).
    ModifierRequiresFeatureOfSize,
    /// Orientation, location, or runout tolerance references a datum label not declared on the model.
    UnknownDatumReference,
    /// Orientation, location, or runout tolerance omits a required datum reference.
    MissingRequiredDatum,
    /// Target or datum surface geometry kind is incompatible with the GD&T characteristic.
    IncompatibleTargetGeometry,
    /// Persistent `PmiAnchor` could not be resolved against the live B-Rep (stale/dangling).
    DanglingAnchor,
    /// Two `DatumFeature`s declare the same datum letter on the same body/document.
    DuplicateDatumLabel,
    /// Datum feature anchor surface cannot establish the requested `DatumGeometryKind`.
    InvalidDatumGeometry,
    /// Live B-Rep measured deviation exceeds the specified tolerance zone.
    ToleranceExceeded,
    /// Geometric deviation cannot be measured without an independent nominal reference surface
    /// (for example, `ProfileOfSurface` without a nominal comparison surface).
    UnsupportedEvaluation,
    /// Structural definition error (non-positive tolerance, invalid label, duplicate datum frame).
    InvalidDefinition,
}

/// One typed diagnostic emitted during live semantic PMI validation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PmiViolation {
    pub entity_id: String,
    pub kind: PmiViolationKind,
    pub message: String,
}

/// Overall evaluation status for one [`SemanticFeatureControlFrame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PmiFrameStatus {
    /// Semantically legal and live B-Rep measured deviation is within tolerance.
    Valid,
    /// Semantically legal, but live B-Rep measured deviation exceeds `tolerance_mm`.
    OutOfTolerance,
    /// Semantically legal, but geometric deviation requires an independent nominal reference
    /// surface that is not available on the single live B-Rep face.
    Unsupported,
    /// Failed semantic rules, datum lookup, geometry compatibility, or anchor resolution.
    Invalid,
}

/// Live validation result for one [`DatumFeature`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PmiDatumEvaluation {
    pub datum_id: String,
    pub label: char,
    pub datum_kind: DatumGeometryKind,
    pub resolved_face_id: Option<u64>,
    pub valid: bool,
    pub violations: Vec<PmiViolation>,
}

/// Live validation result for one [`SemanticFeatureControlFrame`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PmiFrameEvaluation {
    pub frame_id: String,
    pub standard: PmiStandard,
    pub characteristic: SemanticGdtKind,
    pub status: PmiFrameStatus,
    pub tolerance_mm: f64,
    pub measured_deviation_mm: Option<f64>,
    pub target_face_id: Option<u64>,
    pub violations: Vec<PmiViolation>,
}

/// Complete deterministic validation report returned by [`validate_pmi`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PmiValidationReport {
    pub valid: bool,
    pub datums: Vec<PmiDatumEvaluation>,
    pub frames: Vec<PmiFrameEvaluation>,
    pub violations: Vec<PmiViolation>,
}

#[derive(Clone, Copy, Debug)]
enum ResolvedDatumGeom {
    Plane { normal: Vector3 },
    Axis { origin: Point3, dir: Vector3 },
    CenterPlane { normal: Vector3 },
}

impl ResolvedDatumGeom {
    fn is_feature_of_size(self) -> bool {
        matches!(self, Self::Axis { .. } | Self::CenterPlane { .. })
    }
}

/// Resolve a persistent [`PmiAnchor`] against a deterministic body map.
pub fn resolve_pmi_anchor<'a>(
    anchor: &PmiAnchor,
    bodies: &'a BTreeMap<String, &'a Body>,
) -> Option<(&'a Body, &'a Face)> {
    let body = *bodies.get(&anchor.body_id)?;
    if let Some(fid) = anchor.face_id {
        let target = EntityId::new(fid);
        let face = body
            .shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .find(|f| f.id == target)?;
        return Some((body, face));
    }
    if let Some(sel) = anchor.selector.as_ref() {
        let matched = select_faces(body, None, sel).ok()?;
        let first = *matched.first()?;
        let face = body
            .shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .find(|f| f.id == first)?;
        return Some((body, face));
    }
    if let Some(tag) = anchor.anchor_id.as_deref() {
        return resolve_named_anchor(body, tag).map(|f| (body, f));
    }
    None
}

fn resolve_named_anchor<'a>(body: &'a Body, tag: &str) -> Option<&'a Face> {
    let trimmed = tag.trim();
    if let Some(rest) = trimmed.strip_prefix("face:")
        && let Ok(num) = rest.trim().parse::<u64>()
    {
        if let Some(face) = body
            .shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .find(|f| f.id == EntityId::new(num))
        {
            return Some(face);
        }
        return body
            .shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .nth(num as usize);
    }
    if let Ok(num) = trimmed.parse::<u64>() {
        return body
            .shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .find(|f| f.id == EntityId::new(num));
    }
    let selector = match trimmed.to_ascii_lowercase().as_str() {
        "top" => Some(FaceSelector::Top),
        "bottom" => Some(FaceSelector::Bottom),
        "front" => Some(FaceSelector::Front),
        "back" => Some(FaceSelector::Back),
        "left" => Some(FaceSelector::Left),
        "right" => Some(FaceSelector::Right),
        "cylinder" | "cyl" | "bore" | "shaft" => Some(FaceSelector::SurfaceKind {
            surface: SurfaceKindFilter::Cylinder,
        }),
        _ => None,
    };
    if let Some(sel) = selector
        && let Ok(matched) = select_faces(body, None, &sel)
        && let Some(&first) = matched.first()
    {
        return body
            .shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .find(|f| f.id == first);
    }
    None
}

/// Validate semantic `datums` and `frames` against live B-Rep `bodies` authored in millimetres.
///
/// Evaluations are completely deterministic (`BTreeMap`/`BTreeSet` only) and never panic on
/// stale anchors, missing bodies, or malformed definitions.
pub fn validate_pmi(
    bodies: &[(&str, &Body)],
    datums: &[DatumFeature],
    frames: &[SemanticFeatureControlFrame],
) -> PmiValidationReport {
    validate_pmi_with_unit_scale(bodies, datums, frames, 1.0)
}

/// Validate semantic `datums` and `frames` against live B-Rep `bodies` whose coordinates are
/// stored in document units with `mm_per_unit` millimetres per document unit (e.g. `25.4` for
/// inches, `10.0` for centimetres, `1.0` for millimetres).
///
/// Measured geometric deviations are converted to millimetres before comparing against each
/// frame's [`SemanticFeatureControlFrame::tolerance_mm`].
pub fn validate_pmi_with_unit_scale(
    bodies: &[(&str, &Body)],
    datums: &[DatumFeature],
    frames: &[SemanticFeatureControlFrame],
    mm_per_unit: f64,
) -> PmiValidationReport {
    let unit_scale = if mm_per_unit.is_finite() && mm_per_unit > 0.0 {
        mm_per_unit
    } else {
        1.0
    };
    let body_map: BTreeMap<String, &Body> = bodies
        .iter()
        .map(|(name, body)| ((*name).to_owned(), *body))
        .collect();

    let mut all_violations = Vec::new();
    let mut datum_evals = Vec::with_capacity(datums.len());
    let mut resolved_datums: BTreeMap<char, (ResolvedDatumGeom, Option<u64>)> = BTreeMap::new();
    let mut seen_labels: BTreeSet<char> = BTreeSet::new();

    for datum in datums {
        let mut violations = Vec::new();
        if let Err(err) = datum.validate() {
            violations.push(PmiViolation {
                entity_id: datum.id.clone(),
                kind: PmiViolationKind::InvalidDefinition,
                message: err.to_string(),
            });
        }
        if !seen_labels.insert(datum.label) {
            violations.push(PmiViolation {
                entity_id: datum.id.clone(),
                kind: PmiViolationKind::DuplicateDatumLabel,
                message: format!("duplicate datum label `{}`", datum.label),
            });
        }

        let mut resolved_face_id = None;
        if violations.is_empty() {
            match resolve_pmi_anchor(&datum.anchor, &body_map) {
                Some((body, face)) => {
                    resolved_face_id = Some(face.id.value());
                    match extract_datum_geom(body, face, datum.datum_kind, unit_scale) {
                        Ok(geom) => {
                            resolved_datums.insert(datum.label, (geom, resolved_face_id));
                        }
                        Err(msg) => {
                            violations.push(PmiViolation {
                                entity_id: datum.id.clone(),
                                kind: PmiViolationKind::InvalidDatumGeometry,
                                message: msg,
                            });
                        }
                    }
                }
                None => {
                    violations.push(PmiViolation {
                        entity_id: datum.id.clone(),
                        kind: PmiViolationKind::DanglingAnchor,
                        message: format!(
                            "datum `{}` ({}) anchor on body `{}` could not be resolved on live B-Rep",
                            datum.id, datum.label, datum.anchor.body_id
                        ),
                    });
                }
            }
        }

        let valid = violations.is_empty();
        all_violations.extend(violations.iter().cloned());
        datum_evals.push(PmiDatumEvaluation {
            datum_id: datum.id.clone(),
            label: datum.label,
            datum_kind: datum.datum_kind,
            resolved_face_id,
            valid,
            violations,
        });
    }

    let mut frame_evals = Vec::with_capacity(frames.len());
    for frame in frames {
        let eval = evaluate_frame(frame, &body_map, &resolved_datums, unit_scale);
        all_violations.extend(eval.violations.iter().cloned());
        frame_evals.push(eval);
    }

    PmiValidationReport {
        valid: all_violations.is_empty(),
        datums: datum_evals,
        frames: frame_evals,
        violations: all_violations,
    }
}

fn evaluate_frame(
    frame: &SemanticFeatureControlFrame,
    body_map: &BTreeMap<String, &Body>,
    resolved_datums: &BTreeMap<char, (ResolvedDatumGeom, Option<u64>)>,
    mm_per_unit: f64,
) -> PmiFrameEvaluation {
    let mut violations = Vec::new();
    if let Err(err) = frame.validate() {
        violations.push(PmiViolation {
            entity_id: frame.id.clone(),
            kind: PmiViolationKind::InvalidDefinition,
            message: err.to_string(),
        });
    }

    // Standard-level semantic rules.
    if frame.characteristic.is_form_tolerance() {
        if !frame.datum_frame.is_empty() {
            violations.push(PmiViolation {
                entity_id: frame.id.clone(),
                kind: PmiViolationKind::ForbiddenDatumOnFormTolerance,
                message: format!(
                    "form tolerance `{}` ({}) cannot reference datums",
                    frame.id,
                    frame.characteristic.ascii_tag()
                ),
            });
        }
        if frame.material_condition != MaterialCondition::Rfs {
            violations.push(PmiViolation {
                entity_id: frame.id.clone(),
                kind: PmiViolationKind::InvalidMaterialModifier,
                message: format!(
                    "form tolerance `{}` ({}) cannot carry `{}` material condition modifier",
                    frame.id,
                    frame.characteristic.ascii_tag(),
                    frame.material_condition.as_str()
                ),
            });
        }
    }

    if frame.characteristic.requires_datum() && frame.datum_frame.is_empty() {
        violations.push(PmiViolation {
            entity_id: frame.id.clone(),
            kind: PmiViolationKind::MissingRequiredDatum,
            message: format!(
                "tolerance `{}` ({}) requires at least one declared datum reference",
                frame.id,
                frame.characteristic.ascii_tag()
            ),
        });
    }

    // Resolve all referenced datums in order.
    let mut datum_geoms = Vec::with_capacity(frame.datum_frame.len());
    for entry in &frame.datum_frame {
        match resolved_datums.get(&entry.label) {
            Some((geom, _)) => {
                if entry.modifier != MaterialCondition::Rfs && !geom.is_feature_of_size() {
                    violations.push(PmiViolation {
                        entity_id: frame.id.clone(),
                        kind: PmiViolationKind::ModifierRequiresFeatureOfSize,
                        message: format!(
                            "datum reference `{}` with `{}` modifier must be a feature of size (axis or center plane)",
                            entry.label,
                            entry.modifier.as_str()
                        ),
                    });
                }
                datum_geoms.push(*geom);
            }
            None => {
                violations.push(PmiViolation {
                    entity_id: frame.id.clone(),
                    kind: PmiViolationKind::UnknownDatumReference,
                    message: format!(
                        "frame `{}` references undeclared or invalid datum `{}`",
                        frame.id, entry.label
                    ),
                });
            }
        }
    }

    // Resolve target anchor against live B-Rep.
    let target_resolved = resolve_pmi_anchor(&frame.target, body_map);
    let target_face_id = target_resolved.map(|(_, f)| f.id.value());
    let Some((body, face)) = target_resolved else {
        violations.push(PmiViolation {
            entity_id: frame.id.clone(),
            kind: PmiViolationKind::DanglingAnchor,
            message: format!(
                "frame `{}` target anchor on body `{}` could not be resolved on live B-Rep",
                frame.id, frame.target.body_id
            ),
        });
        return PmiFrameEvaluation {
            frame_id: frame.id.clone(),
            standard: frame.standard,
            characteristic: frame.characteristic,
            status: PmiFrameStatus::Invalid,
            tolerance_mm: frame.tolerance_mm,
            measured_deviation_mm: None,
            target_face_id: None,
            violations,
        };
    };

    let Some(surface) = body.surface(face.surface) else {
        violations.push(PmiViolation {
            entity_id: frame.id.clone(),
            kind: PmiViolationKind::DanglingAnchor,
            message: format!(
                "frame `{}` target face `{}` has no carrier surface",
                frame.id, face.id
            ),
        });
        return PmiFrameEvaluation {
            frame_id: frame.id.clone(),
            standard: frame.standard,
            characteristic: frame.characteristic,
            status: PmiFrameStatus::Invalid,
            tolerance_mm: frame.tolerance_mm,
            measured_deviation_mm: None,
            target_face_id,
            violations,
        };
    };

    // Feature-of-size check for MMC/LMC on non-form tolerances.
    if !frame.characteristic.is_form_tolerance()
        && frame.material_condition != MaterialCondition::Rfs
        && !is_feature_of_size(surface)
    {
        violations.push(PmiViolation {
            entity_id: frame.id.clone(),
            kind: PmiViolationKind::ModifierRequiresFeatureOfSize,
            message: format!(
                "frame `{}` applies `{}` modifier to a non-feature-of-size surface (`{}`)",
                frame.id,
                frame.material_condition.as_str(),
                surface_kind_name(surface)
            ),
        });
    }

    // Target geometry compatibility check.
    if frame.characteristic.requires_cylindrical_or_revolved()
        && !is_cylindrical_or_revolved(surface)
    {
        violations.push(PmiViolation {
            entity_id: frame.id.clone(),
            kind: PmiViolationKind::IncompatibleTargetGeometry,
            message: format!(
                "frame `{}` ({}) requires cylindrical or revolved target geometry, got `{}`",
                frame.id,
                frame.characteristic.ascii_tag(),
                surface_kind_name(surface)
            ),
        });
    }
    if matches!(frame.characteristic, SemanticGdtKind::Flatness) && !is_planar_or_freeform(surface)
    {
        violations.push(PmiViolation {
            entity_id: frame.id.clone(),
            kind: PmiViolationKind::IncompatibleTargetGeometry,
            message: format!(
                "frame `{}` (FLAT) requires planar or evaluable surface target, got `{}`",
                frame.id,
                surface_kind_name(surface)
            ),
        });
    }

    if !violations.is_empty() {
        return PmiFrameEvaluation {
            frame_id: frame.id.clone(),
            standard: frame.standard,
            characteristic: frame.characteristic,
            status: PmiFrameStatus::Invalid,
            tolerance_mm: frame.tolerance_mm,
            measured_deviation_mm: None,
            target_face_id,
            violations,
        };
    }

    // Measure live geometric deviation against the B-Rep and convert into millimetres.
    let measured =
        match measure_frame_deviation(frame, body, face, surface, &datum_geoms, mm_per_unit) {
            Ok(dev) => {
                let dev_mm = dev * mm_per_unit;
                if dev_mm.abs() < 1e-12 { 0.0 } else { dev_mm }
            }
            Err((kind, message)) => {
                let status = if kind == PmiViolationKind::UnsupportedEvaluation {
                    PmiFrameStatus::Unsupported
                } else {
                    PmiFrameStatus::Invalid
                };
                violations.push(PmiViolation {
                    entity_id: frame.id.clone(),
                    kind,
                    message,
                });
                return PmiFrameEvaluation {
                    frame_id: frame.id.clone(),
                    standard: frame.standard,
                    characteristic: frame.characteristic,
                    status,
                    tolerance_mm: frame.tolerance_mm,
                    measured_deviation_mm: None,
                    target_face_id,
                    violations,
                };
            }
        };

    let status = if measured <= frame.tolerance_mm + 1e-9 {
        PmiFrameStatus::Valid
    } else {
        violations.push(PmiViolation {
            entity_id: frame.id.clone(),
            kind: PmiViolationKind::ToleranceExceeded,
            message: format!(
                "frame `{}` ({}) measured deviation {:.6} mm exceeds tolerance {:.6} mm",
                frame.id,
                frame.characteristic.ascii_tag(),
                measured,
                frame.tolerance_mm
            ),
        });
        PmiFrameStatus::OutOfTolerance
    };

    PmiFrameEvaluation {
        frame_id: frame.id.clone(),
        standard: frame.standard,
        characteristic: frame.characteristic,
        status,
        tolerance_mm: frame.tolerance_mm,
        measured_deviation_mm: Some(measured),
        target_face_id,
        violations,
    }
}

fn measure_frame_deviation(
    frame: &SemanticFeatureControlFrame,
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    datums: &[ResolvedDatumGeom],
    mm_per_unit: f64,
) -> Result<f64, (PmiViolationKind, String)> {
    let samples = sample_face_points(body, face, surface);
    if samples.is_empty() {
        return Err((
            PmiViolationKind::DanglingAnchor,
            format!("target face `{}` carries no evaluable vertices", face.id),
        ));
    }

    match frame.characteristic {
        SemanticGdtKind::Flatness => {
            let normal = face_unit_normal(body, face, surface).ok_or_else(|| {
                (
                    PmiViolationKind::IncompatibleTargetGeometry,
                    format!("flatness target face `{}` has no surface normal", face.id),
                )
            })?;
            certify_projection_span(frame, body, face, surface, &samples, normal, mm_per_unit)
        }
        SemanticGdtKind::Cylindricity => {
            let (origin, axis) = surface_axis(surface).ok_or_else(|| {
                (
                    PmiViolationKind::IncompatibleTargetGeometry,
                    format!(
                        "cylindricity target face `{}` has no axis of revolution",
                        face.id
                    ),
                )
            })?;
            super::runout::measure_runout(
                &frame.id,
                frame.characteristic.ascii_tag(),
                body,
                face,
                surface,
                &samples,
                origin,
                axis,
                true,
                frame.tolerance_mm,
                mm_per_unit,
            )
        }
        SemanticGdtKind::Parallelism => {
            let primary = *datums.first().ok_or_else(|| {
                (
                    PmiViolationKind::MissingRequiredDatum,
                    "parallelism requires a primary datum".to_owned(),
                )
            })?;
            measure_parallelism(frame, body, face, surface, &samples, primary, mm_per_unit)
        }
        SemanticGdtKind::Perpendicularity => {
            let primary = *datums.first().ok_or_else(|| {
                (
                    PmiViolationKind::MissingRequiredDatum,
                    "perpendicularity requires a primary datum".to_owned(),
                )
            })?;
            measure_perpendicularity(frame, body, face, surface, &samples, primary, mm_per_unit)
        }
        SemanticGdtKind::Concentricity => {
            let primary = *datums.first().ok_or_else(|| {
                (
                    PmiViolationKind::MissingRequiredDatum,
                    "concentricity requires a primary datum axis".to_owned(),
                )
            })?;
            let ResolvedDatumGeom::Axis {
                origin: d_orig,
                dir: d_dir,
            } = primary
            else {
                return Err((
                    PmiViolationKind::IncompatibleTargetGeometry,
                    format!(
                        "frame `{}` (CONC) requires a datum axis, not a planar datum",
                        frame.id
                    ),
                ));
            };
            let (t_orig, t_dir) = surface_axis(surface).ok_or_else(|| {
                (
                    PmiViolationKind::IncompatibleTargetGeometry,
                    format!("frame `{}` target face has no axis", frame.id),
                )
            })?;
            Ok(2.0 * axis_max_radial_offset(&samples, t_orig, t_dir, d_orig, d_dir))
        }
        SemanticGdtKind::Position => {
            if datums.is_empty() {
                return Err((
                    PmiViolationKind::MissingRequiredDatum,
                    "position requires at least one datum".to_owned(),
                ));
            }
            measure_position(
                &frame.id,
                face,
                surface,
                &samples,
                datums,
                frame.diameter_zone,
            )
        }
        SemanticGdtKind::Runout { total } => {
            let primary = *datums.first().ok_or_else(|| {
                (
                    PmiViolationKind::MissingRequiredDatum,
                    "runout requires a primary datum axis".to_owned(),
                )
            })?;
            let ResolvedDatumGeom::Axis {
                origin: d_orig,
                dir: d_dir,
            } = primary
            else {
                return Err((
                    PmiViolationKind::IncompatibleTargetGeometry,
                    format!(
                        "frame `{}` (RUNOUT) requires a datum axis, not a planar datum",
                        frame.id
                    ),
                ));
            };
            super::runout::measure_runout(
                &frame.id,
                frame.characteristic.ascii_tag(),
                body,
                face,
                surface,
                &samples,
                d_orig,
                d_dir,
                total,
                frame.tolerance_mm,
                mm_per_unit,
            )
        }
        SemanticGdtKind::ProfileOfSurface {
            bilateral,
            unequal_outer_mm,
        } => {
            // Projecting a face's samples back onto its own carrier surface measures ~0 regardless
            // of displacement relative to referenced datums or unilateral/unequal profile zones.
            // Refuse to falsely certify ProfileOfSurface without an independent nominal reference.
            let qualifier = if !frame.datum_frame.is_empty() {
                "datum-referenced"
            } else if !bilateral || unequal_outer_mm.is_some() {
                "unilateral/unequal"
            } else {
                "surface"
            };
            Err((
                PmiViolationKind::UnsupportedEvaluation,
                format!(
                    "frame `{}` (PROF) requires an independent nominal reference surface to \
                     evaluate {qualifier} profile deviation; refusing to certify by self-projection",
                    frame.id
                ),
            ))
        }
    }
}

fn measure_parallelism(
    frame: &SemanticFeatureControlFrame,
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    samples: &[Point3],
    primary: ResolvedDatumGeom,
    mm_per_unit: f64,
) -> Result<f64, (PmiViolationKind, String)> {
    match primary {
        ResolvedDatumGeom::Plane { normal: d_n, .. }
        | ResolvedDatumGeom::CenterPlane { normal: d_n, .. } => {
            if let Some((_, t_dir)) = surface_axis(surface) {
                let span = projection_span(samples, t_dir);
                Ok(span * t_dir.dot(d_n).abs())
            } else {
                certify_projection_span(frame, body, face, surface, samples, d_n, mm_per_unit)
            }
        }
        ResolvedDatumGeom::Axis { dir: d_dir, .. } => {
            if let Some((_, t_dir)) = surface_axis(surface) {
                let span = projection_span(samples, t_dir);
                Ok(span * t_dir.cross(d_dir).length())
            } else if let Some(t_n) = face_unit_normal(body, face, surface) {
                let n_perp = t_n - d_dir * t_n.dot(d_dir);
                if let Some(u) = n_perp.normalized() {
                    certify_projection_span(frame, body, face, surface, samples, u, mm_per_unit)
                } else {
                    Ok(perpendicular_span(samples, d_dir))
                }
            } else {
                Err((
                    PmiViolationKind::IncompatibleTargetGeometry,
                    "parallelism target has neither planar normal nor axis".to_owned(),
                ))
            }
        }
    }
}

fn measure_perpendicularity(
    frame: &SemanticFeatureControlFrame,
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    samples: &[Point3],
    primary: ResolvedDatumGeom,
    mm_per_unit: f64,
) -> Result<f64, (PmiViolationKind, String)> {
    match primary {
        ResolvedDatumGeom::Plane { normal: d_n, .. }
        | ResolvedDatumGeom::CenterPlane { normal: d_n, .. } => {
            if let Some((_, t_dir)) = surface_axis(surface) {
                let span = projection_span(samples, t_dir);
                Ok(span * t_dir.cross(d_n).length())
            } else if let Some(t_n) = face_unit_normal(body, face, surface) {
                let perp_component = t_n - d_n * t_n.dot(d_n);
                if let Some(u) = perp_component.normalized() {
                    certify_projection_span(frame, body, face, surface, samples, u, mm_per_unit)
                } else {
                    // Target plane is parallel to the datum plane (90° error from perpendicular).
                    Ok(bounding_diagonal(samples))
                }
            } else {
                Err((
                    PmiViolationKind::IncompatibleTargetGeometry,
                    "perpendicularity target has neither planar normal nor axis".to_owned(),
                ))
            }
        }
        ResolvedDatumGeom::Axis { dir: d_dir, .. } => {
            if let Some((_, t_dir)) = surface_axis(surface) {
                let span = projection_span(samples, t_dir);
                Ok(span * t_dir.dot(d_dir).abs())
            } else {
                certify_projection_span(frame, body, face, surface, samples, d_dir, mm_per_unit)
            }
        }
    }
}

/// Soundly evaluate projection span along `unit_dir`: if samples already witness a tolerance
/// violation (`sampled > tol`), return `Ok(sampled)` (`OutOfTolerance`); if `surface` is a NURBS
/// patch, certify `Valid` only when the active control-net convex-hull upper bound on the trimmed
/// UV domain is also `<= tol`, otherwise return `UnsupportedEvaluation`.
fn certify_projection_span(
    frame: &SemanticFeatureControlFrame,
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    samples: &[Point3],
    unit_dir: Vector3,
    mm_per_unit: f64,
) -> Result<f64, (PmiViolationKind, String)> {
    let sampled = projection_span(samples, unit_dir);
    if sampled * mm_per_unit > frame.tolerance_mm + 1e-9 {
        return Ok(sampled);
    }
    if let Some(patch) = unwrap_nurbs_surface(surface) {
        let hull_span =
            nurbs_active_control_net_projection_span(body, face, patch, surface, unit_dir);
        if hull_span * mm_per_unit > frame.tolerance_mm + 1e-9 {
            return Err((
                PmiViolationKind::UnsupportedEvaluation,
                format!(
                    "frame `{}` ({}) on NURBS face `{}` sampled {:.6} mm within tol {:.6} mm, \
                     but active control-net convex-hull bound {:.6} mm exceeds tolerance; \
                     refusing to certify without a tighter bound",
                    frame.id,
                    frame.characteristic.ascii_tag(),
                    face.id,
                    sampled * mm_per_unit,
                    frame.tolerance_mm,
                    hull_span * mm_per_unit
                ),
            ));
        }
    }
    Ok(sampled)
}

/// Bounding diagonal of `points` projected into the plane perpendicular to unit axis `d_dir`.
fn perpendicular_span(points: &[Point3], d_dir: Vector3) -> f64 {
    let helper = if d_dir.x.abs() < 0.9 {
        Vector3::new(1.0, 0.0, 0.0)
    } else {
        Vector3::new(0.0, 1.0, 0.0)
    };
    let Some(e1) = d_dir.cross(helper).normalized() else {
        return bounding_diagonal(points);
    };
    let Some(e2) = d_dir.cross(e1).normalized() else {
        return bounding_diagonal(points);
    };
    let s1 = projection_span(points, e1);
    let s2 = projection_span(points, e2);
    s1.hypot(s2)
}

fn measure_position(
    frame_id: &str,
    face: &Face,
    surface: &SurfaceDef,
    samples: &[Point3],
    datums: &[ResolvedDatumGeom],
    diameter_zone: bool,
) -> Result<f64, (PmiViolationKind, String)> {
    let mult = if diameter_zone { 2.0 } else { 1.0 };
    let Some((t_orig, t_dir)) = surface_axis(surface) else {
        // Without explicit nominal basic location dimensions on the frame, measuring a planar
        // or freeform face's projection span checks only flatness/orientation and would falsely
        // certify laterally displaced faces as `Valid`.
        return Err((
            PmiViolationKind::UnsupportedEvaluation,
            format!(
                "frame `{frame_id}` (POS) on non-axial target face `{}` requires nominal basic \
                 location dimensions; refusing to certify from orientation/flatness alone",
                face.id
            ),
        ));
    };

    // Coaxial cylinder-to-datum-axis position has an exact zero nominal radial offset; without a
    // nominally coaxial datum axis (e.g. planar datums only or a cross-axis), lateral location
    // depends on basic dimensions not carried by the frame.
    let has_coaxial_axis_datum = datums.iter().any(|datum| {
        matches!(
            datum,
            ResolvedDatumGeom::Axis { dir: d_dir, .. }
                if t_dir.dot(*d_dir).abs() >= std::f64::consts::FRAC_1_SQRT_2
        )
    });
    if !has_coaxial_axis_datum {
        return Err((
            PmiViolationKind::UnsupportedEvaluation,
            format!(
                "frame `{frame_id}` (POS) requires a coaxial datum axis or explicit nominal basic \
                 dimensions to evaluate lateral location; refusing to certify from orientation alone"
            ),
        ));
    }

    let mut worst = 0.0_f64;
    for datum in datums {
        let dev = match *datum {
            ResolvedDatumGeom::Axis {
                origin: d_orig,
                dir: d_dir,
            } => mult * axis_max_radial_offset(samples, t_orig, t_dir, d_orig, d_dir),
            ResolvedDatumGeom::Plane { normal: d_n, .. }
            | ResolvedDatumGeom::CenterPlane { normal: d_n, .. } => {
                let span = projection_span(samples, t_dir);
                if t_dir.dot(d_n).abs() >= std::f64::consts::FRAC_1_SQRT_2 {
                    // Axis is nominally perpendicular to datum plane.
                    span * t_dir.cross(d_n).length()
                } else {
                    // Axis is nominally parallel to secondary/tertiary datum plane.
                    span * t_dir.dot(d_n).abs()
                }
            }
        };
        worst = worst.max(dev);
    }
    Ok(worst)
}

fn extract_datum_geom(
    body: &Body,
    face: &Face,
    kind: DatumGeometryKind,
    mm_per_unit: f64,
) -> Result<ResolvedDatumGeom, String> {
    let surface = body
        .surface(face.surface)
        .ok_or_else(|| format!("datum face `{}` has no carrier surface", face.id))?;
    match kind {
        DatumGeometryKind::Plane => {
            if let SurfaceDef::Plane { normal, .. } = surface {
                let n = normal
                    .normalized()
                    .ok_or_else(|| "datum plane normal is zero".to_owned())?;
                let oriented = if face.sense == Sense::Reversed {
                    n * -1.0
                } else {
                    n
                };
                return Ok(ResolvedDatumGeom::Plane { normal: oriented });
            }
            if let Some(n) = face_unit_normal(body, face, surface)
                && let Some(patch) = unwrap_nurbs_surface(surface)
            {
                let pts = sample_face_points(body, face, surface);
                let hull = nurbs_active_control_net_projection_span(body, face, patch, surface, n);
                if projection_span(&pts, n) * mm_per_unit <= 1e-4 && hull * mm_per_unit <= 1e-4 {
                    return Ok(ResolvedDatumGeom::Plane { normal: n });
                }
            }
            Err(format!(
                "datum kind `plane` requires a planar face, got `{}`",
                surface_kind_name(surface)
            ))
        }
        DatumGeometryKind::Axis => {
            let (origin, dir) = surface_axis(surface).ok_or_else(|| {
                format!(
                    "datum kind `axis` requires a cylindrical, conical, toroidal, or revolved face, got `{}`",
                    surface_kind_name(surface)
                )
            })?;
            Ok(ResolvedDatumGeom::Axis { origin, dir })
        }
        DatumGeometryKind::CenterPlane => {
            if let Some(n) = face_unit_normal(body, face, surface) {
                if let Some(patch) = unwrap_nurbs_surface(surface) {
                    let pts = sample_face_points(body, face, surface);
                    let hull =
                        nurbs_active_control_net_projection_span(body, face, patch, surface, n);
                    if projection_span(&pts, n) * mm_per_unit <= 1e-4 && hull * mm_per_unit <= 1e-4
                    {
                        return Ok(ResolvedDatumGeom::CenterPlane { normal: n });
                    }
                } else {
                    return Ok(ResolvedDatumGeom::CenterPlane { normal: n });
                }
            }
            if let Some((origin, dir)) = surface_axis(surface) {
                return Ok(ResolvedDatumGeom::Axis { origin, dir });
            }
            Err(format!(
                "datum kind `center_plane` cannot be derived from `{}`",
                surface_kind_name(surface)
            ))
        }
    }
}

pub(crate) fn is_feature_of_size(surface: &SurfaceDef) -> bool {
    match surface {
        SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. } | SurfaceDef::Sphere { .. } => true,
        SurfaceDef::Offset { base, .. } => is_feature_of_size(base),
        _ => false,
    }
}

pub(crate) fn is_cylindrical_or_revolved(surface: &SurfaceDef) -> bool {
    match surface {
        SurfaceDef::Cylinder { .. }
        | SurfaceDef::Cone { .. }
        | SurfaceDef::Revolution { .. }
        | SurfaceDef::Torus { .. } => true,
        SurfaceDef::Offset { base, .. } => is_cylindrical_or_revolved(base),
        _ => false,
    }
}

fn is_planar_or_freeform(surface: &SurfaceDef) -> bool {
    match surface {
        SurfaceDef::Plane { .. } | SurfaceDef::Nurbs(_) => true,
        SurfaceDef::Offset { base, .. } => is_planar_or_freeform(base),
        _ => false,
    }
}

fn surface_kind_name(surface: &SurfaceDef) -> &'static str {
    match surface {
        SurfaceDef::Plane { .. } => "plane",
        SurfaceDef::Cylinder { .. } => "cylinder",
        SurfaceDef::Cone { .. } => "cone",
        SurfaceDef::Sphere { .. } => "sphere",
        SurfaceDef::Extrusion { .. } => "extrusion",
        SurfaceDef::Torus { .. } => "torus",
        SurfaceDef::Revolution { .. } => "revolution",
        SurfaceDef::Nurbs(_) => "nurbs",
        SurfaceDef::Offset { .. } => "offset",
    }
}

pub(crate) fn surface_axis(surface: &SurfaceDef) -> Option<(Point3, Vector3)> {
    match surface {
        SurfaceDef::Cylinder { origin, axis, .. } => Some((*origin, axis.normalized()?)),
        SurfaceDef::Cone { apex, axis, .. } => Some((*apex, axis.normalized()?)),
        SurfaceDef::Torus { centre, axis, .. } => Some((*centre, axis.normalized()?)),
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            ..
        } => Some((*axis_origin, axis_dir.normalized()?)),
        SurfaceDef::Offset { base, .. } => surface_axis(base),
        _ => None,
    }
}

fn face_unit_normal(body: &Body, face: &Face, surface: &SurfaceDef) -> Option<Vector3> {
    let raw = match surface {
        SurfaceDef::Plane { normal, .. } => normal.normalized()?,
        SurfaceDef::Nurbs(patch) => {
            let uv_samples = nurbs_trimmed_uv_samples(body, face, patch, surface);
            let mut sum = Vector3::ZERO;
            for (u, v) in uv_samples {
                let s = surface.eval(u, v);
                if s.normal.length() > 1e-12 {
                    sum = sum + s.normal;
                }
            }
            sum.normalized()?
        }
        SurfaceDef::Offset { base, .. } => return face_unit_normal(body, face, base),
        _ => return None,
    };
    Some(if face.sense == Sense::Reversed {
        raw * -1.0
    } else {
        raw
    })
}

fn unwrap_nurbs_surface(surface: &SurfaceDef) -> Option<&cadio_model::NurbsSurface> {
    match surface {
        SurfaceDef::Nurbs(patch) => Some(patch),
        SurfaceDef::Offset { base, .. } => unwrap_nurbs_surface(base),
        _ => None,
    }
}

struct NurbsUvTrim {
    u: [f64; 2],
    v: [f64; 2],
    loops: Vec<(bool, Vec<[f64; 2]>)>,
}

/// Extract trimmed UV bounding box and UV trim loop polygons for a NURBS face.
fn nurbs_trimmed_uv_bounds(
    body: &Body,
    face: &Face,
    patch: &cadio_model::NurbsSurface,
    surface: &SurfaceDef,
) -> NurbsUvTrim {
    let ([dom_u0, dom_u1], [dom_v0, dom_v1]) = patch.domain();
    let tol = body.tolerance.linear().max(1e-7);

    let mut uv_loops: Vec<(bool, Vec<[f64; 2]>)> = Vec::new();
    for ring in &face.loops {
        let mut poly: Vec<[f64; 2]> = Vec::new();
        for coedge in &ring.coedges {
            if let Some(pc) = coedge.pcurve.as_ref() {
                for step in 0..8 {
                    let frac = step as f64 / 8.0;
                    let t = if coedge.sense == Sense::Reversed {
                        1.0 - frac
                    } else {
                        frac
                    };
                    let uv = pc.point_at(t);
                    if uv.x.is_finite() && uv.y.is_finite() {
                        poly.push([uv.x, uv.y]);
                    }
                }
            } else if let Some(edge) = body.edge(coedge.edge)
                && let Some(curve) = body.curve(edge.curve)
            {
                for step in 0..8 {
                    let frac = step as f64 / 8.0;
                    let t = if coedge.sense == Sense::Reversed {
                        1.0 - frac
                    } else {
                        frac
                    };
                    let pt = curve.point_at(t);
                    if let Some(proj) = surface.closest_point(pt, None, tol) {
                        poly.push([proj.u, proj.v]);
                    }
                }
            }
        }
        if poly.len() >= 3 {
            uv_loops.push((ring.internal, poly));
        }
    }

    let (u, v) = if let Some(fd) = face.domain {
        (
            [
                fd.u0.min(fd.u1).clamp(dom_u0, dom_u1),
                fd.u0.max(fd.u1).clamp(dom_u0, dom_u1),
            ],
            [
                fd.v0.min(fd.v1).clamp(dom_v0, dom_v1),
                fd.v0.max(fd.v1).clamp(dom_v0, dom_v1),
            ],
        )
    } else if let Some((_, outer)) = uv_loops
        .iter()
        .find(|(internal, _)| !internal)
        .or_else(|| uv_loops.first())
    {
        let mut lo_u = f64::INFINITY;
        let mut hi_u = f64::NEG_INFINITY;
        let mut lo_v = f64::INFINITY;
        let mut hi_v = f64::NEG_INFINITY;
        for &[u, v] in outer {
            lo_u = lo_u.min(u);
            hi_u = hi_u.max(u);
            lo_v = lo_v.min(v);
            hi_v = hi_v.max(v);
        }
        (
            [lo_u.clamp(dom_u0, dom_u1), hi_u.clamp(dom_u0, dom_u1)],
            [lo_v.clamp(dom_v0, dom_v1), hi_v.clamp(dom_v0, dom_v1)],
        )
    } else {
        ([dom_u0, dom_u1], [dom_v0, dom_v1])
    };
    NurbsUvTrim {
        u,
        v,
        loops: uv_loops,
    }
}

/// Exact B-spline convex-hull upper bound on projection span along `unit_dir` over all control
/// points whose basis functions have support overlapping the face's trimmed UV bounding box.
fn nurbs_active_control_net_projection_span(
    body: &Body,
    face: &Face,
    patch: &cadio_model::NurbsSurface,
    surface: &SurfaceDef,
    unit_dir: Vector3,
) -> f64 {
    let trim = nurbs_trimmed_uv_bounds(body, face, patch, surface);
    let [u0, u1] = trim.u;
    let [v0, v1] = trim.v;
    let nu = patch.control.len();
    let nv = patch.control.first().map_or(0, Vec::len);
    if nu == 0 || nv == 0 {
        return f64::INFINITY;
    }
    let active_indices = |knots: &[f64], n: usize, deg: usize, a: f64, b: f64| -> Vec<usize> {
        let mut out = Vec::new();
        let eps = if b > a + 1e-12 {
            ((b - a) * 1e-9).min(1e-9)
        } else {
            -1e-12
        };
        for i in 0..n {
            let Some(&k_lo) = knots.get(i) else {
                continue;
            };
            let Some(&k_hi) = knots.get(i + deg + 1) else {
                continue;
            };
            if b > a + 1e-12 {
                if k_lo < b - eps && k_hi > a + eps {
                    out.push(i);
                }
            } else if k_lo <= b + 1e-12 && k_hi >= a - 1e-12 {
                out.push(i);
            }
        }
        out
    };

    let active_u = active_indices(&patch.knots_u, nu, patch.degree_u, u0, u1);
    let active_v = active_indices(&patch.knots_v, nv, patch.degree_v, v0, v1);
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &i in &active_u {
        for &j in &active_v {
            let d = Vector3::from(patch.control[i][j]).dot(unit_dir);
            lo = lo.min(d);
            hi = hi.max(d);
        }
    }
    if lo.is_finite() && hi.is_finite() {
        (hi - lo).max(0.0)
    } else {
        f64::INFINITY
    }
}

/// Sample interior `(u, v)` coordinates of a trimmed NURBS face restricted to `face.domain`
/// and `face.loops` (uniform stations plus active knot-span midpoints, inside outer trim and
/// outside any internal hole loops).
fn nurbs_trimmed_uv_samples(
    body: &Body,
    face: &Face,
    patch: &cadio_model::NurbsSurface,
    surface: &SurfaceDef,
) -> Vec<(f64, f64)> {
    let ([dom_u0, dom_u1], [dom_v0, dom_v1]) = patch.domain();
    let trim = nurbs_trimmed_uv_bounds(body, face, patch, surface);
    let [u0, u1] = trim.u;
    let [v0, v1] = trim.v;
    let uv_loops = trim.loops;

    let axis_stations = |knots: &[f64], a: f64, b: f64| -> Vec<f64> {
        let mut pts = Vec::new();
        for k in 1..=5 {
            pts.push(a + (b - a) * (k as f64 / 6.0));
        }
        for pair in knots.windows(2) {
            if pair[1] > pair[0] + 1e-12 {
                let lo = pair[0].max(a);
                let hi = pair[1].min(b);
                if hi > lo + 1e-12 {
                    pts.push(0.5 * (lo + hi));
                }
            }
        }
        pts.sort_by(f64::total_cmp);
        pts.dedup_by(|x, y| (*x - *y).abs() <= 1e-12);
        if pts.len() > 32 {
            let stride = pts.len().div_ceil(32);
            pts = pts.into_iter().step_by(stride).collect();
        }
        pts
    };

    let u_stations = axis_stations(&patch.knots_u, u0, u1);
    let v_stations = axis_stations(&patch.knots_v, v0, v1);
    let has_outer_loop = uv_loops.iter().any(|(internal, _)| !internal) || !uv_loops.is_empty();
    let mut samples = Vec::new();
    for &u in &u_stations {
        for &v in &v_stations {
            if !has_outer_loop || uv_inside_face_loops([u, v], &uv_loops) {
                samples.push((u, v));
            }
        }
    }
    // Fallback to boundary loop UV vertices if a narrow sliver missed all interior grid stations.
    if samples.is_empty()
        && let Some((_, outer)) = uv_loops
            .iter()
            .find(|(internal, _)| !internal)
            .or_else(|| uv_loops.first())
    {
        for &[u, v] in outer {
            samples.push((u.clamp(dom_u0, dom_u1), v.clamp(dom_v0, dom_v1)));
        }
    }
    samples
}

fn uv_inside_face_loops(pt: [f64; 2], loops: &[(bool, Vec<[f64; 2]>)]) -> bool {
    let mut in_outer = false;
    let mut any_outer = false;
    for (idx, (internal, poly)) in loops.iter().enumerate() {
        let is_hole = *internal && idx > 0;
        if !is_hole {
            any_outer = true;
            if point_in_uv_polygon(pt, poly) {
                in_outer = true;
            }
        }
    }
    if any_outer && !in_outer {
        return false;
    }
    for (idx, (internal, poly)) in loops.iter().enumerate() {
        if *internal && idx > 0 && point_in_uv_polygon(pt, poly) {
            return false;
        }
    }
    true
}

fn point_in_uv_polygon(pt: [f64; 2], poly: &[[f64; 2]]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let [xi, yi] = poly[i];
        let [xj, yj] = poly[j];
        let crosses = (yi > pt[1]) != (yj > pt[1]);
        if crosses {
            let x_intersect = xj + (pt[1] - yj) * (xi - xj) / (yi - yj);
            if pt[0] < x_intersect {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

pub(crate) fn sample_face_points(body: &Body, face: &Face, surface: &SurfaceDef) -> Vec<Point3> {
    let mut pts = Vec::new();
    for ring in &face.loops {
        for coedge in &ring.coedges {
            if let Some(edge) = body.edge(coedge.edge) {
                for vid in edge.vertices {
                    if let Some(v) = body.vertex(vid) {
                        pts.push(v.point);
                    }
                }
                if let Some(curve) = body.curve(edge.curve) {
                    let steps = if matches!(curve, cadio_model::CurveDef::Line { .. }) {
                        4
                    } else {
                        32
                    };
                    for step in 0..=steps {
                        pts.push(curve.point_at(step as f64 / steps as f64));
                    }
                }
            }
        }
    }
    if let SurfaceDef::Nurbs(patch) = surface {
        for (u, v) in nurbs_trimmed_uv_samples(body, face, patch, surface) {
            pts.push(surface.eval(u, v).point);
        }
    }
    pts
}

pub(crate) fn average_point(points: &[Point3]) -> Option<Point3> {
    if points.is_empty() {
        return None;
    }
    let inv = 1.0 / points.len() as f64;
    let mut sx = 0.0;
    let mut sy = 0.0;
    let mut sz = 0.0;
    for p in points {
        sx += p.x;
        sy += p.y;
        sz += p.z;
    }
    Some(Point3::new(sx * inv, sy * inv, sz * inv))
}

fn projection_span(points: &[Point3], unit_dir: Vector3) -> f64 {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for p in points {
        let d = Vector3::from(*p).dot(unit_dir);
        lo = lo.min(d);
        hi = hi.max(d);
    }
    if lo.is_finite() && hi.is_finite() {
        (hi - lo).max(0.0)
    } else {
        0.0
    }
}

pub(super) fn radial_distance(point: Point3, origin: Point3, unit_axis: Vector3) -> f64 {
    let delta = point - origin;
    let axial = unit_axis * delta.dot(unit_axis);
    (delta - axial).length()
}

pub(super) fn radial_span(points: &[Point3], origin: Point3, unit_axis: Vector3) -> f64 {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for p in points {
        let r = radial_distance(*p, origin, unit_axis);
        lo = lo.min(r);
        hi = hi.max(r);
    }
    if lo.is_finite() && hi.is_finite() {
        (hi - lo).max(0.0)
    } else {
        0.0
    }
}

fn axis_max_radial_offset(
    samples: &[Point3],
    target_origin: Point3,
    target_axis: Vector3,
    datum_origin: Point3,
    datum_axis: Vector3,
) -> f64 {
    let mut t_min = f64::INFINITY;
    let mut t_max = f64::NEG_INFINITY;
    for p in samples {
        let t = (*p - target_origin).dot(target_axis);
        t_min = t_min.min(t);
        t_max = t_max.max(t);
    }
    if !t_min.is_finite() || !t_max.is_finite() {
        return radial_distance(target_origin, datum_origin, datum_axis);
    }
    let p0 = target_origin + target_axis * t_min;
    let p1 = target_origin + target_axis * t_max;
    radial_distance(p0, datum_origin, datum_axis).max(radial_distance(p1, datum_origin, datum_axis))
}

fn bounding_diagonal(points: &[Point3]) -> f64 {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in points {
        lo[0] = lo[0].min(p.x);
        lo[1] = lo[1].min(p.y);
        lo[2] = lo[2].min(p.z);
        hi[0] = hi[0].max(p.x);
        hi[1] = hi[1].max(p.y);
        hi[2] = hi[2].max(p.z);
    }
    if !lo[0].is_finite() {
        return 0.0;
    }
    let dx = hi[0] - lo[0];
    let dy = hi[1] - lo[1];
    let dz = hi[2] - lo[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}
