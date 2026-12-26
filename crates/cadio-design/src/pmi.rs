//! Typed fluent Rust DSL builders for Semantic MBD/PMI (`Datum` and `Fcf`).
//!
//! Lowers into portable `.cadio` commands (`doc.add_datum_feature`, `doc.add_fcf`)
//! with upfront semantic GD&T validation before lowering so invalid tolerances,
//! forbidden datums on form tolerances (`Flatness`, `Cylindricity`), invalid
//! material condition modifiers, or missing required datums fail early with a
//! typed [`PmiDesignError`] naming the offending feature and parameter.

use std::fmt;

use cadio_model::commands::{
    ADD_DATUM_FEATURE, ADD_FCF, AddDatumFeatureParams, AddFcfParams, DatumRefParam,
};
use cadio_model::{
    DatumGeometryKind, FaceSelector, MaterialCondition, PmiAnchor, PmiStandard,
    SemanticFeatureControlFrame, SemanticGdtKind,
};

use crate::part::Part;
use crate::selector::FaceQuery;
use crate::sketch::IntoMm;

/// Typed error returned when a DSL semantic PMI declaration fails upfront validation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PmiDesignError {
    pub feature: String,
    pub param: String,
    pub message: String,
}

impl PmiDesignError {
    pub fn new(
        feature: impl Into<String>,
        param: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            feature: feature.into(),
            param: param.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for PmiDesignError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "PMI feature `{}` parameter `{}`: {}",
            self.feature, self.param, self.message
        )
    }
}

impl std::error::Error for PmiDesignError {}

/// Anchor target carried by a DSL [`Datum`] or [`Fcf`] builder.
#[derive(Clone, Debug, PartialEq)]
pub enum PmiTargetSpec {
    Face {
        body: String,
        face_id: u64,
    },
    Anchor {
        body: String,
        anchor_id: String,
    },
    Selector {
        body: String,
        selector: FaceSelector,
    },
}

impl PmiTargetSpec {
    fn into_resolved_parts(
        self,
        resolve_body: impl Fn(&str) -> String,
    ) -> (String, Option<u64>, Option<String>, Option<FaceSelector>) {
        match self {
            Self::Face { body, face_id } => (resolve_body(&body), Some(face_id), None, None),
            Self::Anchor { body, anchor_id } => (resolve_body(&body), None, Some(anchor_id), None),
            Self::Selector { body, selector } => (resolve_body(&body), None, None, Some(selector)),
        }
    }
}

/// Fluent Rust DSL builder for a semantic [`cadio_model::DatumFeature`].
#[derive(Clone, Debug, PartialEq)]
pub struct Datum {
    pub(crate) label: char,
    pub(crate) datum_kind: DatumGeometryKind,
    pub(crate) target: Option<PmiTargetSpec>,
}

impl Datum {
    /// Construct a datum feature with explicit geometry kind.
    pub fn new(label: char, datum_kind: DatumGeometryKind) -> Self {
        Self {
            label,
            datum_kind,
            target: None,
        }
    }

    /// Construct a planar datum feature (`DatumGeometryKind::Plane`).
    pub fn plane(label: char) -> Self {
        Self::new(label, DatumGeometryKind::Plane)
    }

    /// Construct an axial datum feature (`DatumGeometryKind::Axis`).
    pub fn axis(label: char) -> Self {
        Self::new(label, DatumGeometryKind::Axis)
    }

    /// Construct a center-plane datum feature (`DatumGeometryKind::CenterPlane`).
    pub fn center_plane(label: char) -> Self {
        Self::new(label, DatumGeometryKind::CenterPlane)
    }

    /// Attach this datum to a specific persistent B-Rep face ID on `body`.
    pub fn on_face(mut self, body: impl Into<String>, face_id: u64) -> Self {
        self.target = Some(PmiTargetSpec::Face {
            body: body.into(),
            face_id,
        });
        self
    }

    /// Attach this datum to a named topological anchor on `body`.
    pub fn on_anchor(mut self, body: impl Into<String>, anchor_id: impl Into<String>) -> Self {
        self.target = Some(PmiTargetSpec::Anchor {
            body: body.into(),
            anchor_id: anchor_id.into(),
        });
        self
    }

    /// Attach this datum to a semantic [`FaceSelector`] (or [`FaceQuery`]) on `body`.
    pub fn on_selector(
        mut self,
        body: impl Into<String>,
        selector: impl Into<FaceSelector>,
    ) -> Self {
        self.target = Some(PmiTargetSpec::Selector {
            body: body.into(),
            selector: selector.into(),
        });
        self
    }

    /// Attach this datum using a fluent [`FaceQuery`] selector on `body`.
    pub fn on_faces(mut self, body: impl Into<String>, query: FaceQuery) -> Self {
        self.target = Some(PmiTargetSpec::Selector {
            body: body.into(),
            selector: query.into_selector(),
        });
        self
    }

    /// Validate and lower this datum builder into [`AddDatumFeatureParams`].
    pub fn to_params(
        self,
        feature_id: &str,
        resolve_body: impl Fn(&str) -> String,
    ) -> Result<AddDatumFeatureParams, PmiDesignError> {
        if !self.label.is_ascii_uppercase() {
            return Err(PmiDesignError::new(
                feature_id,
                "label",
                format!(
                    "datum label `{}` must be a single uppercase ASCII letter A..=Z",
                    self.label
                ),
            ));
        }
        let Some(target) = self.target else {
            return Err(PmiDesignError::new(
                feature_id,
                "target",
                "datum feature must declare an attachment via `.on_face(...)`, `.on_anchor(...)`, or `.on_selector(...)`",
            ));
        };
        let (body_id, face_id, anchor_id, selector) = target.into_resolved_parts(resolve_body);
        let params = AddDatumFeatureParams {
            id: Some(feature_id.to_owned()),
            label: self.label.to_string(),
            body_id,
            face_id,
            anchor_id,
            selector,
            datum_kind: self.datum_kind,
        };
        params
            .validate()
            .map_err(|msg| PmiDesignError::new(feature_id, "datum", msg))?;
        Ok(params)
    }
}

/// Fluent Rust DSL builder for a semantic [`SemanticFeatureControlFrame`].
#[derive(Clone, Debug, PartialEq)]
pub struct Fcf {
    pub(crate) standard: PmiStandard,
    pub(crate) characteristic: SemanticGdtKind,
    pub(crate) diameter_zone: bool,
    pub(crate) tolerance_mm: f64,
    pub(crate) material_condition: MaterialCondition,
    pub(crate) datum_frame: Vec<DatumRefParam>,
    pub(crate) target: Option<PmiTargetSpec>,
}

impl Fcf {
    fn with_kind(characteristic: SemanticGdtKind, tolerance: impl IntoMm) -> Self {
        Self {
            standard: PmiStandard::Iso1101,
            characteristic,
            diameter_zone: false,
            tolerance_mm: tolerance.into_mm(),
            material_condition: MaterialCondition::Rfs,
            datum_frame: Vec::new(),
            target: None,
        }
    }

    /// Flatness form tolerance (refuses datum references and MMC/LMC modifiers).
    pub fn flatness(tolerance: impl IntoMm) -> Self {
        Self::with_kind(SemanticGdtKind::Flatness, tolerance)
    }

    /// Cylindricity form tolerance (refuses datum references and MMC/LMC modifiers).
    pub fn cylindricity(tolerance: impl IntoMm) -> Self {
        Self::with_kind(SemanticGdtKind::Cylindricity, tolerance)
    }

    /// Parallelism orientation tolerance.
    pub fn parallelism(tolerance: impl IntoMm) -> Self {
        Self::with_kind(SemanticGdtKind::Parallelism, tolerance)
    }

    /// Perpendicularity orientation tolerance.
    pub fn perpendicularity(tolerance: impl IntoMm) -> Self {
        Self::with_kind(SemanticGdtKind::Perpendicularity, tolerance)
    }

    /// Concentricity location tolerance (defaults to cylindrical `Ø` tolerance zone).
    pub fn concentricity(tolerance: impl IntoMm) -> Self {
        Self::with_kind(SemanticGdtKind::Concentricity, tolerance).diameter_zone()
    }

    /// True position tolerance.
    pub fn position(tolerance: impl IntoMm) -> Self {
        Self::with_kind(SemanticGdtKind::Position, tolerance)
    }

    /// Circular runout tolerance (`Runout { total: false }`).
    pub fn circular_runout(tolerance: impl IntoMm) -> Self {
        Self::with_kind(SemanticGdtKind::Runout { total: false }, tolerance)
    }

    /// Total runout tolerance (`Runout { total: true }`).
    pub fn total_runout(tolerance: impl IntoMm) -> Self {
        Self::with_kind(SemanticGdtKind::Runout { total: true }, tolerance)
    }

    /// Profile of a surface tolerance (bilateral equal disposition by default).
    pub fn profile_of_surface(tolerance: impl IntoMm) -> Self {
        Self::with_kind(
            SemanticGdtKind::ProfileOfSurface {
                bilateral: true,
                unequal_outer_mm: None,
            },
            tolerance,
        )
    }

    /// Select the governing PMI standard (`Iso1101`, `AsmeY14_5`, or `GbT1182`).
    pub fn standard(mut self, standard: PmiStandard) -> Self {
        self.standard = standard;
        self
    }

    /// Mark the tolerance zone as cylindrical (`Ø`).
    pub fn diameter_zone(mut self) -> Self {
        self.diameter_zone = true;
        self
    }

    /// Mark the tolerance zone as non-cylindrical (clear `Ø`).
    pub fn planar_zone(mut self) -> Self {
        self.diameter_zone = false;
        self
    }

    /// Apply Maximum Material Condition (`Ⓜ`) modifier to the tolerance zone.
    pub fn mmc(mut self) -> Self {
        self.material_condition = MaterialCondition::Mmc;
        self
    }

    /// Apply Least Material Condition (`Ⓛ`) modifier to the tolerance zone.
    pub fn lmc(mut self) -> Self {
        self.material_condition = MaterialCondition::Lmc;
        self
    }

    /// Use Regardless of Feature Size (`RFS`, default).
    pub fn rfs(mut self) -> Self {
        self.material_condition = MaterialCondition::Rfs;
        self
    }

    /// Set the tolerance zone [`MaterialCondition`] explicitly.
    pub fn material_condition(mut self, modifier: MaterialCondition) -> Self {
        self.material_condition = modifier;
        self
    }

    /// Configure an unequally disposed `ProfileOfSurface` outer allowance (`UZ` in ISO 1101 / `Ⓤ` in ASME Y14.5).
    pub fn unequal_outer(mut self, outer: impl IntoMm) -> Self {
        if let SemanticGdtKind::ProfileOfSurface {
            ref mut bilateral,
            ref mut unequal_outer_mm,
        } = self.characteristic
        {
            *bilateral = false;
            *unequal_outer_mm = Some(outer.into_mm());
        }
        self
    }

    /// Configure `ProfileOfSurface` bilateral flag explicitly.
    pub fn bilateral(mut self, bilateral_flag: bool) -> Self {
        if let SemanticGdtKind::ProfileOfSurface {
            ref mut bilateral, ..
        } = self.characteristic
        {
            *bilateral = bilateral_flag;
        }
        self
    }

    /// Append a datum reference (RFS) in primary -> secondary -> tertiary order.
    pub fn datum(mut self, label: char) -> Self {
        self.datum_frame.push(DatumRefParam {
            label: label.to_string(),
            modifier: MaterialCondition::Rfs,
        });
        self
    }

    /// Append a datum reference with Maximum Material Boundary (`Ⓜ`) modifier.
    pub fn datum_mmc(mut self, label: char) -> Self {
        self.datum_frame.push(DatumRefParam {
            label: label.to_string(),
            modifier: MaterialCondition::Mmc,
        });
        self
    }

    /// Append a datum reference with Least Material Boundary (`Ⓛ`) modifier.
    pub fn datum_lmc(mut self, label: char) -> Self {
        self.datum_frame.push(DatumRefParam {
            label: label.to_string(),
            modifier: MaterialCondition::Lmc,
        });
        self
    }

    /// Append a datum reference with an explicit [`MaterialCondition`].
    pub fn datum_ref(mut self, label: char, modifier: MaterialCondition) -> Self {
        self.datum_frame.push(DatumRefParam {
            label: label.to_string(),
            modifier,
        });
        self
    }

    /// Target a specific persistent B-Rep face ID on `body`.
    pub fn on_face(mut self, body: impl Into<String>, face_id: u64) -> Self {
        self.target = Some(PmiTargetSpec::Face {
            body: body.into(),
            face_id,
        });
        self
    }

    /// Target a named topological anchor on `body`.
    pub fn on_anchor(mut self, body: impl Into<String>, anchor_id: impl Into<String>) -> Self {
        self.target = Some(PmiTargetSpec::Anchor {
            body: body.into(),
            anchor_id: anchor_id.into(),
        });
        self
    }

    /// Target a semantic [`FaceSelector`] on `body`.
    pub fn on_selector(
        mut self,
        body: impl Into<String>,
        selector: impl Into<FaceSelector>,
    ) -> Self {
        self.target = Some(PmiTargetSpec::Selector {
            body: body.into(),
            selector: selector.into(),
        });
        self
    }

    /// Target a fluent [`FaceQuery`] selector on `body`.
    pub fn on_faces(mut self, body: impl Into<String>, query: FaceQuery) -> Self {
        self.target = Some(PmiTargetSpec::Selector {
            body: body.into(),
            selector: query.into_selector(),
        });
        self
    }

    /// Validate upfront semantic GD&T rules and lower into [`AddFcfParams`].
    pub fn to_params(
        self,
        feature_id: &str,
        resolve_body: impl Fn(&str) -> String,
    ) -> Result<AddFcfParams, PmiDesignError> {
        // Semantic upfront checks before lowering.
        if !self.tolerance_mm.is_finite() || self.tolerance_mm <= 0.0 {
            return Err(PmiDesignError::new(
                feature_id,
                "tolerance_mm",
                format!(
                    "tolerance value must be finite and positive, got {}",
                    self.tolerance_mm
                ),
            ));
        }
        if self.characteristic.is_form_tolerance() {
            if !self.datum_frame.is_empty() {
                return Err(PmiDesignError::new(
                    feature_id,
                    "datum_frame",
                    format!(
                        "form tolerance `{}` forbids datum references",
                        self.characteristic.ascii_tag()
                    ),
                ));
            }
            if self.material_condition != MaterialCondition::Rfs {
                return Err(PmiDesignError::new(
                    feature_id,
                    "material_condition",
                    format!(
                        "form tolerance `{}` forbids MMC/LMC modifiers",
                        self.characteristic.ascii_tag()
                    ),
                ));
            }
        }
        if self.characteristic.requires_datum() && self.datum_frame.is_empty() {
            return Err(PmiDesignError::new(
                feature_id,
                "datum_frame",
                format!(
                    "tolerance `{}` requires at least one datum reference",
                    self.characteristic.ascii_tag()
                ),
            ));
        }

        let Some(target) = self.target else {
            return Err(PmiDesignError::new(
                feature_id,
                "target",
                "feature control frame must declare a target via `.on_face(...)`, `.on_anchor(...)`, or `.on_selector(...)`",
            ));
        };
        let (body_id, face_id, anchor_id, selector) = target.into_resolved_parts(resolve_body);

        let params = AddFcfParams {
            id: Some(feature_id.to_owned()),
            standard: self.standard,
            characteristic: self.characteristic,
            diameter_zone: self.diameter_zone,
            tolerance_mm: self.tolerance_mm,
            material_condition: self.material_condition,
            datum_frame: self.datum_frame,
            body_id,
            face_id,
            anchor_id,
            selector,
        };
        params
            .validate()
            .map_err(|msg| PmiDesignError::new(feature_id, "fcf", msg))?;

        // Cross-check neutral SemanticFeatureControlFrame invariants as well.
        let datum_entries = params
            .datum_frame
            .iter()
            .map(|d| {
                let c = d.label.trim().chars().next().unwrap_or('?');
                cadio_model::DatumRefEntry::with_modifier(c, d.modifier)
            })
            .collect();
        let frame = SemanticFeatureControlFrame {
            id: feature_id.to_owned(),
            standard: params.standard,
            characteristic: params.characteristic,
            diameter_zone: params.diameter_zone,
            tolerance_mm: params.tolerance_mm,
            material_condition: params.material_condition,
            datum_frame: datum_entries,
            target: PmiAnchor {
                body_id: params.body_id.clone(),
                face_id: params.face_id,
                anchor_id: params.anchor_id.clone(),
                selector: params.selector.clone(),
            },
        };
        frame
            .validate()
            .map_err(|err| PmiDesignError::new(feature_id, "fcf", err.to_string()))?;

        Ok(params)
    }
}

impl Part {
    /// Attach a semantic [`Datum`] feature to this part, validating upfront before lowering.
    #[track_caller]
    pub fn try_datum_feature(self, id: &str, datum: Datum) -> Result<Self, PmiDesignError> {
        let mut params = datum.to_params(id, |body| qualify_body_ref(self.name(), body))?;
        params.id = Some(qualify_body_ref(self.name(), id));
        let val = serde_json::to_value(&params)
            .map_err(|err| PmiDesignError::new(id, "params", err.to_string()))?;
        self.push_sketch3d_record(id, ADD_DATUM_FEATURE, val, None)
            .map_err(|err| PmiDesignError::new(id, "id", err.to_string()))
    }

    /// Attach a semantic [`Datum`] feature to this part (panics with typed diagnostic on invalid datum).
    #[track_caller]
    pub fn datum_feature(self, id: &str, datum: Datum) -> Self {
        self.try_datum_feature(id, datum)
            .unwrap_or_else(|err| panic!("{err}"))
    }

    /// Attach a semantic [`Fcf`] (Feature Control Frame) to this part, validating upfront before lowering.
    #[track_caller]
    pub fn try_feature_control_frame(self, id: &str, fcf: Fcf) -> Result<Self, PmiDesignError> {
        let mut params = fcf.to_params(id, |body| qualify_body_ref(self.name(), body))?;
        params.id = Some(qualify_body_ref(self.name(), id));
        let val = serde_json::to_value(&params)
            .map_err(|err| PmiDesignError::new(id, "params", err.to_string()))?;
        self.push_sketch3d_record(id, ADD_FCF, val, None)
            .map_err(|err| PmiDesignError::new(id, "id", err.to_string()))
    }

    /// Attach a semantic [`Fcf`] to this part (panics with typed diagnostic on invalid FCF).
    #[track_caller]
    pub fn feature_control_frame(self, id: &str, fcf: Fcf) -> Self {
        self.try_feature_control_frame(id, fcf)
            .unwrap_or_else(|err| panic!("{err}"))
    }
}

pub(crate) fn qualify_body_ref(part_name: &str, body: &str) -> String {
    if body.contains('/') {
        body.to_owned()
    } else {
        format!("{part_name}/{body}")
    }
}
