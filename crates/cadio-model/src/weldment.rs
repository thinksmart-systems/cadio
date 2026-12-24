//! Structural weldment metadata contracts: standards-based weld callouts (AWS A2.4 / ISO 2553).
//!
//! Pure data definitions with zero kernel or GPU dependencies. Weld intent is persisted
//! semantically in `.cadio` program records (`doc.weld_callout`) rather than heavy 3D fillet-bead
//! geometry.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Drafting standard governing weld symbol conventions.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum WeldStandard {
    /// AWS A2.4 (arrow side below reference line, other side above).
    #[default]
    AwsA24,
    /// ISO 2553 (continuous + dashed identification reference line).
    Iso2553,
}

impl WeldStandard {
    /// Canonical short label for reports and 2D drawing callouts.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AwsA24 => "aws_a24",
            Self::Iso2553 => "iso_2553",
        }
    }
}

/// Semantic weld joint category represented by a standard weld symbol glyph.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum WeldKind {
    /// Fillet weld (right-triangle symbol).
    #[default]
    Fillet,
    /// Groove weld (V / bevel groove symbol).
    Groove,
    /// Square butt weld (parallel vertical lines).
    Butt,
    /// Plug or slot weld (rectangle symbol).
    Plug,
    /// Seam weld (circle with horizontal lines).
    Seam,
}

impl WeldKind {
    /// Canonical short label for reports and 2D drawing callouts.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fillet => "fillet",
            Self::Groove => "groove",
            Self::Butt => "butt",
            Self::Plug => "plug",
            Self::Seam => "seam",
        }
    }
}

/// Standards-based semantic weld callout attached to one or more bodies in a weldment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WeldCallout {
    /// Drafting standard (`aws_a24` or `iso_2553`).
    #[serde(default)]
    pub standard: WeldStandard,
    /// Weld symbol category (`fillet`, `groove`, `butt`, `plug`, `seam`).
    #[serde(default)]
    pub kind: WeldKind,
    /// Nominal weld leg or throat size in millimetres (must be finite and positive).
    pub size_mm: f64,
    /// Center-to-center pitch in millimetres for intermittent welds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_mm: Option<f64>,
    /// Individual weld segment length in millimetres for intermittent or finite-length welds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_mm: Option<f64>,
    /// All-around perimeter weld flag (circle at leader/reference bend).
    #[serde(default)]
    pub all_around: bool,
    /// Field / site weld flag (flag at leader/reference bend).
    #[serde(default)]
    pub field_weld: bool,
    /// Feature/body IDs joined by this weld callout.
    #[serde(default)]
    pub target_bodies: Vec<String>,
    /// Optional semantic edge or joint anchor identifier for 2D drawing leader attachment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_edge: Option<String>,
}

impl WeldCallout {
    /// Validate that all numeric fields are finite and positive and target bodies are well-formed.
    pub fn validate(&self) -> Result<(), String> {
        if !self.size_mm.is_finite() || self.size_mm <= 0.0 {
            return Err(format!(
                "weld callout `size_mm` must be finite and positive, got {}",
                self.size_mm
            ));
        }
        if let Some(pitch) = self.pitch_mm
            && (!pitch.is_finite() || pitch <= 0.0)
        {
            return Err(format!(
                "weld callout `pitch_mm` must be finite and positive, got {pitch}"
            ));
        }
        if let Some(length) = self.length_mm
            && (!length.is_finite() || length <= 0.0)
        {
            return Err(format!(
                "weld callout `length_mm` must be finite and positive, got {length}"
            ));
        }
        if self.target_bodies.is_empty() {
            return Err("weld callout `target_bodies` must name at least one body".to_owned());
        }
        if self.target_bodies.iter().any(|b| b.trim().is_empty()) {
            return Err("weld callout `target_bodies` contains an empty body id".to_owned());
        }
        if let Some(edge) = &self.anchor_edge
            && edge.trim().is_empty()
        {
            return Err("weld callout `anchor_edge` must not be empty when provided".to_owned());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weld_callout_serde_roundtrip() {
        let callout = WeldCallout {
            standard: WeldStandard::AwsA24,
            kind: WeldKind::Fillet,
            size_mm: 4.0,
            pitch_mm: Some(50.0),
            length_mm: Some(25.0),
            all_around: true,
            field_weld: false,
            target_bodies: vec!["chassis/front".into(), "chassis/left".into()],
            anchor_edge: Some("corner_fl".into()),
        };
        callout.validate().expect("valid callout");
        let json = serde_json::to_string(&callout).expect("serialize");
        let back: WeldCallout = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, callout);
    }

    #[test]
    fn weld_callout_rejects_invalid_size_or_empty_targets() {
        let bad_size = WeldCallout {
            standard: WeldStandard::Iso2553,
            kind: WeldKind::Butt,
            size_mm: 0.0,
            pitch_mm: None,
            length_mm: None,
            all_around: false,
            field_weld: true,
            target_bodies: vec!["a".into()],
            anchor_edge: None,
        };
        assert!(bad_size.validate().is_err());

        let no_targets = WeldCallout {
            size_mm: 3.0,
            target_bodies: Vec::new(),
            ..bad_size
        };
        assert!(no_targets.validate().is_err());
    }
}
