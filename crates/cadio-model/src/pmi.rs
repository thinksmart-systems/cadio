//! Neutral semantic ISO 1101 / ASME Y14.5 / GB/T 1182 MBD/PMI data contracts.
//!
//! Semantic datums (`DatumFeature`) and feature control frames (`SemanticFeatureControlFrame`)
//! attach to persistent B-Rep topology via [`PmiAnchor`]. Structural invariants (finite positive
//! tolerances, valid `A..=Z` datum letters, non-duplicate datum frames of length `<= 3`) are
//! validated upfront here; live B-Rep geometric conformance and feature-of-size checks are
//! evaluated by `cadio-kernel::pmi`.

use std::collections::BTreeSet;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::selector::FaceSelector;

/// Drafting and tolerancing standard governing semantic PMI interpretation and display.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PmiStandard {
    /// ISO 1101 / ISO 8015 (independency principle default).
    #[default]
    Iso1101,
    /// ASME Y14.5-2018 (Rule #1 envelope principle default).
    #[serde(rename = "asme_y14_5")]
    AsmeY14_5,
    /// GB/T 1182 (Chinese national GPS standard aligned with ISO 1101).
    #[serde(rename = "gb_t_1182")]
    GbT1182,
}

impl PmiStandard {
    /// Canonical snake_case identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Iso1101 => "iso1101",
            Self::AsmeY14_5 => "asme_y14_5",
            Self::GbT1182 => "gb_t_1182",
        }
    }

    /// Standard designation for drawings, title blocks, and STEP AP242 notes.
    pub const fn designation(self) -> &'static str {
        match self {
            Self::Iso1101 => "ISO 1101",
            Self::AsmeY14_5 => "ASME Y14.5",
            Self::GbT1182 => "GB/T 1182",
        }
    }

    /// Default dimensional-to-form relationship principle stated by the standard.
    pub const fn default_principle_note(self) -> &'static str {
        match self {
            Self::Iso1101 => "ISO 8015 independency principle",
            Self::AsmeY14_5 => "ASME Y14.5 Rule #1 envelope principle",
            Self::GbT1182 => "GB/T 1182 / GB/T 4249 independency principle",
        }
    }

    /// Parse standard identifier from string tag.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "iso1101" | "iso_1101" | "iso 1101" => Some(Self::Iso1101),
            "asme_y14_5" | "asme y14.5" | "asme_y14.5" | "asmey145" => Some(Self::AsmeY14_5),
            "gb_t_1182" | "gb/t 1182" | "gbt1182" | "gb_t1182" => Some(Self::GbT1182),
            _ => None,
        }
    }
}

impl fmt::Display for PmiStandard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.designation())
    }
}

/// Persistent topological anchor linking a semantic datum or tolerance to live B-Rep geometry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PmiAnchor {
    /// Target body / feature identity in the document.
    pub body_id: String,
    /// Persistent topology `FaceId` / `EntityId` value when bound directly to a face.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_id: Option<u64>,
    /// Optional persistent named anchor or signature token (e.g. `"face:3"` or `"bore_top"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_id: Option<String>,
    /// Optional semantic face selector resolved against the live B-Rep on rebuild.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selector: Option<FaceSelector>,
}

impl PmiAnchor {
    /// Anchor directly to a body face by its persistent `EntityId` integer value.
    pub fn face(body_id: impl Into<String>, face_id: u64) -> Self {
        Self {
            body_id: body_id.into(),
            face_id: Some(face_id),
            anchor_id: None,
            selector: None,
        }
    }

    /// Anchor to a named persistent anchor identifier on a body.
    pub fn named(body_id: impl Into<String>, anchor_id: impl Into<String>) -> Self {
        Self {
            body_id: body_id.into(),
            face_id: None,
            anchor_id: Some(anchor_id.into()),
            selector: None,
        }
    }

    /// Anchor to a face resolved dynamically via a semantic [`FaceSelector`].
    pub fn selector(body_id: impl Into<String>, selector: FaceSelector) -> Self {
        Self {
            body_id: body_id.into(),
            face_id: None,
            anchor_id: None,
            selector: Some(selector),
        }
    }

    /// Validate structural anchor fields.
    pub fn validate(&self) -> Result<(), PmiError> {
        if self.body_id.trim().is_empty() {
            return Err(PmiError::EmptyField { what: "body_id" });
        }
        if let Some(anchor_id) = self.anchor_id.as_deref()
            && anchor_id.trim().is_empty()
        {
            return Err(PmiError::EmptyField { what: "anchor_id" });
        }
        if self.face_id.is_none() && self.anchor_id.is_none() && self.selector.is_none() {
            return Err(PmiError::InvalidAnchor {
                reason: "PMI anchor must specify `face_id`, `anchor_id`, or `selector`".to_owned(),
            });
        }
        Ok(())
    }
}

/// Geometric datum element kind established by a [`DatumFeature`].
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum DatumGeometryKind {
    /// Planar datum face.
    #[default]
    Plane,
    /// Cylindrical, conical, or revolved datum axis.
    Axis,
    /// Derived midplane / center-plane datum feature of size.
    CenterPlane,
}

impl DatumGeometryKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Plane => "plane",
            Self::Axis => "axis",
            Self::CenterPlane => "center_plane",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "plane" => Some(Self::Plane),
            "axis" => Some(Self::Axis),
            "center_plane" | "centerplane" => Some(Self::CenterPlane),
            _ => None,
        }
    }
}

/// A named semantic datum feature (`A`..=`Z`) attached to live B-Rep geometry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DatumFeature {
    /// Stable feature/annotation identifier in the document.
    pub id: String,
    /// Datum label letter (`A`..=`Z`).
    pub label: char,
    /// Persistent topology anchor for the datum geometry.
    pub anchor: PmiAnchor,
    /// Kind of datum geometry established by the anchor.
    #[serde(default)]
    pub datum_kind: DatumGeometryKind,
}

impl DatumFeature {
    /// Validate datum feature fields upfront.
    pub fn validate(&self) -> Result<(), PmiError> {
        if self.id.trim().is_empty() {
            return Err(PmiError::EmptyField { what: "datum id" });
        }
        if !self.label.is_ascii_uppercase() {
            return Err(PmiError::InvalidDatumLabel { label: self.label });
        }
        self.anchor.validate()
    }
}

/// Material condition modifier (ISO 1101 / ASME Y14.5 / GB/T 1182).
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum MaterialCondition {
    /// Regardless of Feature Size (default, unmarked).
    #[default]
    Rfs,
    /// Maximum Material Condition (`Ⓜ` / `(M)`).
    Mmc,
    /// Least Material Condition (`Ⓛ` / `(L)`).
    Lmc,
}

impl MaterialCondition {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rfs => "rfs",
            Self::Mmc => "mmc",
            Self::Lmc => "lmc",
        }
    }

    /// Unicode circled modifier symbol (empty for RFS).
    pub const fn symbol_utf8(self) -> &'static str {
        match self {
            Self::Rfs => "",
            Self::Mmc => "\u{24C2}", // Ⓜ
            Self::Lmc => "\u{24C1}", // Ⓛ
        }
    }

    /// Pure 7-bit ASCII modifier tag (empty for RFS).
    pub const fn ascii_tag(self) -> &'static str {
        match self {
            Self::Rfs => "",
            Self::Mmc => "(M)",
            Self::Lmc => "(L)",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "rfs" | "" => Some(Self::Rfs),
            "mmc" | "m" | "(m)" | "maximum_material_requirement" => Some(Self::Mmc),
            "lmc" | "l" | "(l)" | "least_material_requirement" => Some(Self::Lmc),
            _ => None,
        }
    }
}

/// One ordered datum entry inside a feature control frame's datum reference frame.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct DatumRefEntry {
    /// Referenced datum letter (`A`..=`Z`).
    pub label: char,
    /// Optional material condition modifier applied to this datum reference.
    #[serde(default)]
    pub modifier: MaterialCondition,
}

impl DatumRefEntry {
    /// Reference a datum label at RFS.
    pub const fn new(label: char) -> Self {
        Self {
            label,
            modifier: MaterialCondition::Rfs,
        }
    }

    /// Reference a datum label with an explicit material condition modifier.
    pub const fn with_modifier(label: char, modifier: MaterialCondition) -> Self {
        Self { label, modifier }
    }

    pub fn validate(&self) -> Result<(), PmiError> {
        if !self.label.is_ascii_uppercase() {
            return Err(PmiError::InvalidDatumLabel { label: self.label });
        }
        Ok(())
    }

    /// Format the datum compartment cell in UTF-8 (`A`, `BⓂ`, `CⓁ`).
    pub fn label_utf8(self) -> String {
        format!("{}{}", self.label, self.modifier.symbol_utf8())
    }

    /// Format the datum compartment cell in pure 7-bit ASCII (`A`, `B(M)`, `C(L)`).
    pub fn label_ascii(self) -> String {
        format!("{}{}", self.label, self.modifier.ascii_tag())
    }
}

fn default_true() -> bool {
    true
}

/// All 8 core semantic GD&T geometric tolerance characteristics across ISO 1101 / ASME Y14.5 / GB/T 1182.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SemanticGdtKind {
    /// Form tolerance: planar surface flatness (`▱`).
    Flatness,
    /// Orientation tolerance: parallelism relative to datum(s) (`∥`).
    Parallelism,
    /// Orientation tolerance: perpendicularity relative to datum(s) (`⊥`).
    Perpendicularity,
    /// Location tolerance: concentricity / coaxiality relative to datum axis (`◎`).
    Concentricity,
    /// Location tolerance: true position relative to datum frame (`⌖`).
    Position,
    /// Form tolerance: cylindrical surface cylindricity (`⌭`).
    Cylindricity,
    /// Runout tolerance: circular (`↗`, `total = false`) or total (`⌰`, `total = true`) runout.
    Runout {
        #[serde(default)]
        total: bool,
    },
    /// Profile of a surface tolerance (`⌓`), optionally unequally disposed.
    ProfileOfSurface {
        #[serde(default = "default_true")]
        bilateral: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unequal_outer_mm: Option<f64>,
    },
}

impl SemanticGdtKind {
    /// Unicode geometric characteristic symbol.
    pub const fn symbol_utf8(self) -> &'static str {
        match self {
            Self::Flatness => "\u{25B1}",                // ▱
            Self::Parallelism => "\u{2225}",             // ∥
            Self::Perpendicularity => "\u{22A5}",        // ⊥
            Self::Concentricity => "\u{25CE}",           // ◎
            Self::Position => "\u{2316}",                // ⌖
            Self::Cylindricity => "\u{232D}",            // ⌭
            Self::Runout { total: false } => "\u{2197}", // ↗
            Self::Runout { total: true } => "\u{2330}",  // ⌰
            Self::ProfileOfSurface { .. } => "\u{2313}", // ⌓
        }
    }

    /// 7-bit ASCII characteristic tag used in DXF and plain-ASCII contexts.
    pub const fn ascii_tag(self) -> &'static str {
        match self {
            Self::Flatness => "FLAT",
            Self::Parallelism => "PARA",
            Self::Perpendicularity => "PERP",
            Self::Concentricity => "CONC",
            Self::Position => "POS",
            Self::Cylindricity => "CYL",
            Self::Runout { total: false } => "RUNOUT",
            Self::Runout { total: true } => "TOTRUN",
            Self::ProfileOfSurface { .. } => "PROF",
        }
    }

    /// True for pure form tolerances (`Flatness`, `Cylindricity`), which disallow datum references.
    pub const fn is_form_tolerance(self) -> bool {
        matches!(self, Self::Flatness | Self::Cylindricity)
    }

    /// True for orientation, location, and runout tolerances that require at least one datum.
    pub const fn requires_datum(self) -> bool {
        matches!(
            self,
            Self::Parallelism
                | Self::Perpendicularity
                | Self::Concentricity
                | Self::Position
                | Self::Runout { .. }
        )
    }

    /// True for characteristics that require a cylindrical, conical, or revolved target surface.
    pub const fn requires_cylindrical_or_revolved(self) -> bool {
        matches!(
            self,
            Self::Cylindricity | Self::Concentricity | Self::Runout { .. }
        )
    }
}

/// A first-class neutral semantic GD&T Feature Control Frame attached to a persistent B-Rep anchor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SemanticFeatureControlFrame {
    /// Stable feature/annotation identifier in the document.
    pub id: String,
    /// Governing PMI standard (`ISO 1101`, `ASME Y14.5`, or `GB/T 1182`).
    #[serde(default)]
    pub standard: PmiStandard,
    /// Geometric tolerance characteristic.
    pub characteristic: SemanticGdtKind,
    /// True when the tolerance zone is diametral / cylindrical (`Ø`).
    #[serde(default)]
    pub diameter_zone: bool,
    /// Tolerance zone magnitude in millimetres (must be finite and strictly positive).
    pub tolerance_mm: f64,
    /// Material condition modifier applied to the tolerated feature (`RFS`, `MMC`, `LMC`).
    #[serde(default)]
    pub material_condition: MaterialCondition,
    /// Ordered primary / secondary / tertiary datum reference frame (at most 3 unique labels).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub datum_frame: Vec<DatumRefEntry>,
    /// Persistent topology anchor on the target B-Rep body.
    pub target: PmiAnchor,
}

impl SemanticFeatureControlFrame {
    /// Validate structural data integrity invariants upfront.
    ///
    /// Refuses empty IDs, non-positive or non-finite tolerances, invalid unequal profile zones,
    /// datum letters outside `A..=Z`, duplicate datum references, and `datum_frame.len() > 3`.
    pub fn validate(&self) -> Result<(), PmiError> {
        if self.id.trim().is_empty() {
            return Err(PmiError::EmptyField { what: "fcf id" });
        }
        if !self.tolerance_mm.is_finite() || self.tolerance_mm <= 0.0 {
            return Err(PmiError::InvalidTolerance {
                value: self.tolerance_mm,
            });
        }
        if let SemanticGdtKind::ProfileOfSurface {
            unequal_outer_mm: Some(outer),
            ..
        } = self.characteristic
            && (!outer.is_finite() || outer < 0.0 || outer > self.tolerance_mm)
        {
            return Err(PmiError::InvalidUnequalZone {
                outer_mm: outer,
                tolerance_mm: self.tolerance_mm,
            });
        }
        if self.datum_frame.len() > 3 {
            return Err(PmiError::TooManyDatums {
                count: self.datum_frame.len(),
            });
        }
        let mut seen = BTreeSet::new();
        for entry in &self.datum_frame {
            entry.validate()?;
            if !seen.insert(entry.label) {
                return Err(PmiError::DuplicateDatumReference { label: entry.label });
            }
        }
        self.target.validate()
    }

    /// Validate standard-level semantic rules that can be checked before live B-Rep evaluation
    /// (used by `cadio-design::pmi` before lowering).
    pub fn validate_semantic_rules(&self) -> Result<(), PmiError> {
        self.validate()?;
        if self.characteristic.is_form_tolerance() {
            if !self.datum_frame.is_empty() {
                return Err(PmiError::SemanticRuleViolation {
                    frame_id: self.id.clone(),
                    reason: format!(
                        "form tolerance `{}` cannot reference datums",
                        self.characteristic.ascii_tag()
                    ),
                });
            }
            if self.material_condition != MaterialCondition::Rfs {
                return Err(PmiError::SemanticRuleViolation {
                    frame_id: self.id.clone(),
                    reason: format!(
                        "form tolerance `{}` cannot carry `{}` material condition modifier",
                        self.characteristic.ascii_tag(),
                        self.material_condition.as_str()
                    ),
                });
            }
        }
        if self.characteristic.requires_datum() && self.datum_frame.is_empty() {
            return Err(PmiError::SemanticRuleViolation {
                frame_id: self.id.clone(),
                reason: format!(
                    "`{}` requires at least one datum reference",
                    self.characteristic.ascii_tag()
                ),
            });
        }
        Ok(())
    }

    /// Format the tolerance compartment text in UTF-8 (e.g. `Ø0.05Ⓜ`, `0.10 Ⓤ 0.04`, `0.10 UZ 0`).
    pub fn zone_label_utf8(&self) -> String {
        let mut out = String::new();
        if self.diameter_zone {
            out.push('\u{00D8}');
        }
        out.push_str(&format_pmi_number(self.tolerance_mm));
        out.push_str(self.material_condition.symbol_utf8());
        if let SemanticGdtKind::ProfileOfSurface {
            bilateral,
            unequal_outer_mm,
        } = self.characteristic
        {
            let marker = match self.standard {
                PmiStandard::AsmeY14_5 => " \u{24CA} ",
                PmiStandard::Iso1101 | PmiStandard::GbT1182 => " UZ ",
            };
            if let Some(outer) = unequal_outer_mm {
                out.push_str(marker);
                out.push_str(&format_pmi_number(outer));
            } else if !bilateral {
                out.push_str(marker);
                out.push('0');
            }
        }
        out
    }

    /// Format the tolerance compartment text in pure 7-bit ASCII (e.g. `%%c0.05(M)`, `0.10 (U) 0`).
    pub fn zone_label_ascii(&self) -> String {
        let mut out = String::new();
        if self.diameter_zone {
            out.push_str("%%c");
        }
        out.push_str(&format_pmi_number(self.tolerance_mm));
        out.push_str(self.material_condition.ascii_tag());
        if let SemanticGdtKind::ProfileOfSurface {
            bilateral,
            unequal_outer_mm,
        } = self.characteristic
        {
            let marker = match self.standard {
                PmiStandard::AsmeY14_5 => " (U) ",
                PmiStandard::Iso1101 | PmiStandard::GbT1182 => " UZ ",
            };
            if let Some(outer) = unequal_outer_mm {
                out.push_str(marker);
                out.push_str(&format_pmi_number(outer));
            } else if !bilateral {
                out.push_str(marker);
                out.push('0');
            }
        }
        out
    }
}

/// Collection of semantic MBD/PMI datums and feature control frames carried by a document.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PmiModel {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub datums: Vec<DatumFeature>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frames: Vec<SemanticFeatureControlFrame>,
}

impl PmiModel {
    pub fn is_empty(&self) -> bool {
        self.datums.is_empty() && self.frames.is_empty()
    }

    /// Validate structural invariants of all datums and feature control frames.
    pub fn validate(&self) -> Result<(), PmiError> {
        for datum in &self.datums {
            datum.validate()?;
        }
        for frame in &self.frames {
            frame.validate()?;
        }
        Ok(())
    }
}

/// Upfront validation error for semantic MBD/PMI data structures.
#[derive(Clone, Debug, PartialEq)]
pub enum PmiError {
    EmptyField { what: &'static str },
    InvalidTolerance { value: f64 },
    InvalidUnequalZone { outer_mm: f64, tolerance_mm: f64 },
    InvalidDatumLabel { label: char },
    DuplicateDatumReference { label: char },
    TooManyDatums { count: usize },
    InvalidAnchor { reason: String },
    SemanticRuleViolation { frame_id: String, reason: String },
}

impl fmt::Display for PmiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField { what } => write!(f, "PMI `{what}` must not be empty"),
            Self::InvalidTolerance { value } => write!(
                f,
                "PMI tolerance `{value}` must be finite and strictly positive"
            ),
            Self::InvalidUnequalZone {
                outer_mm,
                tolerance_mm,
            } => write!(
                f,
                "PMI profile unequal outer zone `{outer_mm}` must be finite and within [0, {tolerance_mm}]"
            ),
            Self::InvalidDatumLabel { label } => {
                write!(f, "PMI datum label `{label}` must be an ASCII letter A..=Z")
            }
            Self::DuplicateDatumReference { label } => {
                write!(f, "PMI datum frame references duplicate datum `{label}`")
            }
            Self::TooManyDatums { count } => {
                write!(
                    f,
                    "PMI datum frame carries {count} references; at most 3 (primary/secondary/tertiary) are allowed"
                )
            }
            Self::InvalidAnchor { reason } => f.write_str(reason),
            Self::SemanticRuleViolation { frame_id, reason } => {
                write!(f, "PMI frame `{frame_id}`: {reason}")
            }
        }
    }
}

impl std::error::Error for PmiError {}

/// Format a tolerance value deterministically (at least 2 decimal places, preserving
/// significant digits for sub-0.0001 tolerances, never `-0.00` or truncating positive values to `0.00`).
pub fn format_pmi_number(value: f64) -> String {
    if !value.is_finite() || value == 0.0 {
        return "0.00".to_owned();
    }
    let abs = value.abs();
    let precision = if abs >= 1e-6 {
        10
    } else {
        ((-abs.log10().floor()) as usize).saturating_add(6).min(18)
    };
    let formatted = format!("{value:.precision$}");
    let bytes = formatted.as_bytes();
    let mut end = bytes.len();
    if let Some(dot) = formatted.find('.') {
        let min_end = (dot + 3).min(end);
        while end > min_end && bytes[end - 1] == b'0' {
            end -= 1;
        }
    }
    let trimmed = &formatted[..end];
    if trimmed == "-0.00" {
        "0.00".to_owned()
    } else if trimmed == "0.00" {
        format!("{value:e}")
    } else {
        trimmed.to_owned()
    }
}
