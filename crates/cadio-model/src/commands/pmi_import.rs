//! Typed command payloads for Track 4C Semantic MBD/PMI and 2D Drawing Import:
//! `doc.add_datum_feature`, `doc.add_fcf`, `observe.pmi_validate`, and `doc.import_drawing`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::pmi::{
    DatumFeature, DatumGeometryKind, DatumRefEntry, MaterialCondition, PmiAnchor, PmiStandard,
    SemanticFeatureControlFrame, SemanticGdtKind,
};
use crate::selector::FaceSelector;

/// Attach a semantic datum feature (`A..=Z`) to a persistent B-Rep anchor.
pub const ADD_DATUM_FEATURE: &str = "doc.add_datum_feature";
/// Attach a semantic GD&T Feature Control Frame to a persistent B-Rep anchor.
pub const ADD_FCF: &str = "doc.add_fcf";
/// Read-only live B-Rep geometric and semantic validation of document MBD/PMI.
pub const OBSERVE_PMI_VALIDATE: &str = "observe.pmi_validate";
/// Import an existing 2D DXF R12/R2010 or SVG 1.1 drawing into a Cadio `DrawingSheet`.
pub const IMPORT_DRAWING: &str = "doc.import_drawing";

/// Ordered datum reference entry in `doc.add_fcf` command JSON payloads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DatumRefParam {
    /// Single uppercase ASCII datum letter (`A`..=`Z`).
    pub label: String,
    /// Optional material condition modifier (`rfs`, `mmc`, or `lmc`).
    #[serde(default)]
    pub modifier: MaterialCondition,
}

impl DatumRefParam {
    pub fn to_datum_ref(&self) -> Result<DatumRefEntry, String> {
        let label = parse_datum_letter(&self.label)?;
        Ok(DatumRefEntry::with_modifier(label, self.modifier))
    }
}

/// Typed parameters for `doc.add_datum_feature`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddDatumFeatureParams {
    /// Optional explicit identifier for the datum feature (auto-assigned if omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Datum label letter (`A`..=`Z`).
    pub label: String,
    /// Target body / feature identifier in the document.
    pub body_id: String,
    /// Persistent face `EntityId` on `body_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_id: Option<u64>,
    /// Optional persistent named anchor identifier on `body_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_id: Option<String>,
    /// Optional semantic face selector resolved on `body_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<FaceSelector>,
    /// Geometric datum element kind (`plane`, `axis`, or `center_plane`).
    #[serde(default)]
    pub datum_kind: DatumGeometryKind,
}

impl AddDatumFeatureParams {
    /// Build a validated [`DatumFeature`] with a resolved identifier.
    pub fn to_datum_feature(&self, fallback_id: &str) -> Result<DatumFeature, String> {
        let id = match self.id.as_deref() {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return Err("doc.add_datum_feature `id` must not be empty".to_owned());
                }
                trimmed.to_owned()
            }
            None => fallback_id.to_owned(),
        };
        let label = parse_datum_letter(&self.label)?;
        let anchor = PmiAnchor {
            body_id: self.body_id.trim().to_owned(),
            face_id: self.face_id,
            anchor_id: self.anchor_id.as_deref().map(|s| s.trim().to_owned()),
            selector: self.selector.clone(),
        };
        let datum = DatumFeature {
            id,
            label,
            anchor,
            datum_kind: self.datum_kind,
        };
        datum.validate().map_err(|e| e.to_string())?;
        Ok(datum)
    }

    pub fn validate(&self) -> Result<(), String> {
        self.to_datum_feature("datum_check").map(|_| ())
    }
}

/// Typed parameters for `doc.add_fcf`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AddFcfParams {
    /// Optional explicit identifier for the feature control frame (auto-assigned if omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Governing PMI standard (`iso1101`, `asme_y14_5`, or `gb_t_1182`).
    #[serde(default)]
    pub standard: PmiStandard,
    /// Geometric tolerance characteristic (all 8 core GD&T characteristics).
    pub characteristic: SemanticGdtKind,
    /// True when the tolerance zone is diametral / cylindrical (`Ø`).
    #[serde(default)]
    pub diameter_zone: bool,
    /// Tolerance zone magnitude in millimetres (finite, `> 0.0`).
    pub tolerance_mm: f64,
    /// Material condition modifier applied to the tolerated feature (`rfs`, `mmc`, `lmc`).
    #[serde(default)]
    pub material_condition: MaterialCondition,
    /// Ordered primary / secondary / tertiary datum references.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub datum_frame: Vec<DatumRefParam>,
    /// Target body / feature identifier in the document.
    pub body_id: String,
    /// Persistent face `EntityId` on `body_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_id: Option<u64>,
    /// Optional persistent named anchor identifier on `body_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_id: Option<String>,
    /// Optional semantic face selector resolved on `body_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<FaceSelector>,
}

impl AddFcfParams {
    /// Build a validated [`SemanticFeatureControlFrame`] with a resolved identifier.
    pub fn to_fcf(&self, fallback_id: &str) -> Result<SemanticFeatureControlFrame, String> {
        let id = match self.id.as_deref() {
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    return Err("doc.add_fcf `id` must not be empty".to_owned());
                }
                trimmed.to_owned()
            }
            None => fallback_id.to_owned(),
        };
        let mut datum_frame = Vec::with_capacity(self.datum_frame.len());
        for entry in &self.datum_frame {
            datum_frame.push(entry.to_datum_ref()?);
        }
        let target = PmiAnchor {
            body_id: self.body_id.trim().to_owned(),
            face_id: self.face_id,
            anchor_id: self.anchor_id.as_deref().map(|s| s.trim().to_owned()),
            selector: self.selector.clone(),
        };
        let frame = SemanticFeatureControlFrame {
            id,
            standard: self.standard,
            characteristic: self.characteristic,
            diameter_zone: self.diameter_zone,
            tolerance_mm: self.tolerance_mm,
            material_condition: self.material_condition,
            datum_frame,
            target,
        };
        frame.validate().map_err(|e| e.to_string())?;
        Ok(frame)
    }

    pub fn validate(&self) -> Result<(), String> {
        self.to_fcf("fcf_check").map(|_| ())
    }
}

/// Read-only inspection parameters for `observe.pmi_validate`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObservePmiValidateParams {
    /// Optional body / feature identifier to filter validation; omitted validates all document PMI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_id: Option<String>,
}

impl ObservePmiValidateParams {
    pub fn validate(&self) -> Result<(), String> {
        if let Some(body_id) = self.body_id.as_deref()
            && body_id.trim().is_empty()
        {
            return Err(
                "observe.pmi_validate `body_id` must not be empty when provided".to_owned(),
            );
        }
        Ok(())
    }
}

/// Typed parameters for path-scoped `doc.import_drawing`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ImportDrawingParams {
    /// Filesystem path to an existing DXF R12/R2010 or SVG 1.1 drawing file.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// Optional sheet name under which to store the imported drawing on the document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_name: Option<String>,
    /// Optional chord tolerance in millimetres for spline / Bezier curve approximation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chord_tolerance_mm: Option<f64>,
}

impl ImportDrawingParams {
    pub fn validate(&self) -> Result<(), String> {
        if self.path.trim().is_empty() {
            return Err("doc.import_drawing `path` must not be empty".to_owned());
        }
        if let Some(sheet) = self.sheet_name.as_deref()
            && sheet.trim().is_empty()
        {
            return Err(
                "doc.import_drawing `sheet_name` must not be empty when provided".to_owned(),
            );
        }
        if let Some(tol) = self.chord_tolerance_mm
            && (!tol.is_finite() || tol <= 0.0)
        {
            return Err(format!(
                "doc.import_drawing `chord_tolerance_mm` must be finite and positive, got {tol}"
            ));
        }
        Ok(())
    }
}

fn parse_datum_letter(raw: &str) -> Result<char, String> {
    let trimmed = raw.trim();
    let mut chars = trimmed.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) if ch.is_ascii_uppercase() => Ok(ch),
        _ => Err(format!(
            "PMI datum label `{raw}` must be a single uppercase ASCII letter A..=Z"
        )),
    }
}
