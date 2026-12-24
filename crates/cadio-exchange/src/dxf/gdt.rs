//! GD&T and dimensional tolerance types for DXF/SVG/PDF engineering drawings.

use cadio_kernel::hlr::{DrawingAnnotations, DrawingDimension};

use super::dxf_ascii_sanitize;

/// Symmetric or asymmetric bilateral dimensional tolerance (ISO 286 / ASME Y14.5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DimensionalTolerance {
    /// Symmetric tolerance band formatted as `±<tol>` (e.g. `±0.05`).
    Symmetric(f64),
    /// Asymmetric bilateral tolerance band formatted as `+<upper>/-<lower>` (e.g. `+0.02/-0.01`).
    Bilateral { upper: f64, lower: f64 },
}

impl DimensionalTolerance {
    /// Validate that all tolerance values are finite and non-negative.
    pub fn validate(&self) -> Result<(), String> {
        match *self {
            Self::Symmetric(tol) => {
                if !tol.is_finite() || tol < 0.0 {
                    return Err(format!(
                        "symmetric dimensional tolerance must be finite and non-negative, got {tol}"
                    ));
                }
            }
            Self::Bilateral { upper, lower } => {
                if !upper.is_finite() || !lower.is_finite() || upper < 0.0 || lower < 0.0 {
                    return Err(format!(
                        "bilateral dimensional tolerance (+{upper}/-{lower}) must be finite and non-negative"
                    ));
                }
            }
        }
        Ok(())
    }

    /// Format as a UTF-8 tolerance suffix (`±0.05` or `+0.02/-0.01`).
    pub fn format_utf8(&self) -> String {
        match *self {
            Self::Symmetric(tol) => format!("±{}", format_tol_num(tol)),
            Self::Bilateral { upper, lower } => {
                format!("+{}/-{}", format_tol_num(upper), format_tol_num(lower))
            }
        }
    }

    /// Format as a 7-bit ASCII-safe tolerance suffix (`+/-0.05` or `+0.02/-0.01`).
    pub fn format_ascii(&self) -> String {
        match *self {
            Self::Symmetric(tol) => format!("+/-{}", format_tol_num(tol)),
            Self::Bilateral { upper, lower } => {
                format!("+{}/-{}", format_tol_num(upper), format_tol_num(lower))
            }
        }
    }
}

fn format_tol_num(value: f64) -> String {
    let clean = if value.abs() < 1e-12 { 0.0 } else { value };
    let formatted = format!("{clean:.4}");
    let bytes = formatted.as_bytes();
    let mut end = bytes.len();
    // Preserve at least 2 decimal places (`0.05`, `0.10`), trim trailing zeros beyond 2 decimals.
    if let Some(dot) = formatted.find('.') {
        let min_end = (dot + 3).min(end);
        while end > min_end && bytes[end - 1] == b'0' {
            end -= 1;
        }
    }
    formatted[..end].to_owned()
}

/// A linear or diameter drawing dimension paired with an optional dimensional tolerance.
#[derive(Clone, Debug, PartialEq)]
pub struct TolerancedDimension {
    pub dimension: DrawingDimension,
    pub tolerance: Option<DimensionalTolerance>,
}

impl TolerancedDimension {
    /// Format the combined dimension label with any attached UTF-8 tolerance suffix.
    pub fn display_label(&self) -> Option<String> {
        let base = match &self.dimension {
            DrawingDimension::Linear { label, .. } | DrawingDimension::Diameter { label, .. } => {
                label.as_str()
            }
            DrawingDimension::Centerline { .. } => return None,
        };
        Some(match self.tolerance {
            Some(tol) => format!("{base} {}", tol.format_utf8()),
            None => base.to_owned(),
        })
    }

    /// Format the combined dimension label using pure 7-bit ASCII (`Ø` -> `%%c`, `±` -> `+/-`).
    pub fn display_ascii_label(&self) -> Option<String> {
        let base = match &self.dimension {
            DrawingDimension::Linear { label, .. } | DrawingDimension::Diameter { label, .. } => {
                dxf_ascii_sanitize(label)
            }
            DrawingDimension::Centerline { .. } => return None,
        };
        Some(match self.tolerance {
            Some(tol) => format!("{base} {}", tol.format_ascii()),
            None => base,
        })
    }
}

/// Geometric characteristic symbol for an ISO 1101 / ASME Y14.5 GD&T feature control frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GdtCharacteristic {
    Flatness,
    Perpendicularity,
    Concentricity,
    Position,
    Parallelism,
}

impl GdtCharacteristic {
    /// Unicode geometric characteristic symbol.
    pub const fn symbol_utf8(self) -> &'static str {
        match self {
            Self::Flatness => "\u{25B1}",         // ▱
            Self::Perpendicularity => "\u{22A5}", // ⊥
            Self::Concentricity => "\u{25CE}",    // ◎
            Self::Position => "\u{2316}",         // ⌖
            Self::Parallelism => "\u{2225}",      // ∥
        }
    }

    /// 7-bit ASCII label used as a fallback tag in plain-ASCII exports.
    pub const fn ascii_tag(self) -> &'static str {
        match self {
            Self::Flatness => "FLAT",
            Self::Perpendicularity => "PERP",
            Self::Concentricity => "CONC",
            Self::Position => "POS",
            Self::Parallelism => "PARA",
        }
    }
}

/// One GD&T feature control frame placed on a 2D projected drawing view.
#[derive(Clone, Debug, PartialEq)]
pub struct FeatureControlFrame {
    pub characteristic: GdtCharacteristic,
    /// True when the tolerance zone is cylindrical/diametral (`Ø` prefix).
    pub diameter_zone: bool,
    /// Tolerance zone magnitude in the drawing's length unit.
    pub tolerance: f64,
    /// Ordered datum reference letters (e.g. `["A"]` or `["A", "B"]`).
    pub datums: Vec<String>,
    /// Anchor point on the target feature edge in 2D view coordinates.
    pub anchor: [f64; 2],
    /// Origin corner (top-left in screen space / bottom-left in CAD space) of the frame box.
    pub frame_pos: [f64; 2],
}

impl FeatureControlFrame {
    /// Format the tolerance zone cell in UTF-8 (`Ø0.05` or `0.05`).
    pub fn zone_label_utf8(&self) -> String {
        let num = format_tol_num(self.tolerance);
        if self.diameter_zone {
            format!("\u{00D8}{num}")
        } else {
            num
        }
    }

    /// Format the tolerance zone cell in 7-bit ASCII (`%%c0.05` or `0.05`).
    pub fn zone_label_ascii(&self) -> String {
        let num = format_tol_num(self.tolerance);
        if self.diameter_zone {
            format!("%%c{num}")
        } else {
            num
        }
    }

    /// Validate coordinates, tolerance value, and datum references.
    pub fn validate(&self) -> Result<(), String> {
        if !self.anchor[0].is_finite()
            || !self.anchor[1].is_finite()
            || !self.frame_pos[0].is_finite()
            || !self.frame_pos[1].is_finite()
        {
            return Err("GD&T feature control frame contains non-finite coordinates".to_owned());
        }
        if !self.tolerance.is_finite() || self.tolerance <= 0.0 {
            return Err(format!(
                "GD&T feature control frame tolerance must be finite and positive, got {}",
                self.tolerance
            ));
        }
        for datum in &self.datums {
            if datum.trim().is_empty() {
                return Err("GD&T datum reference letter cannot be empty".to_owned());
            }
        }
        Ok(())
    }
}

/// A datum feature symbol (`[A]`) attached to a geometric element in a 2D drawing view.
#[derive(Clone, Debug, PartialEq)]
pub struct DatumSymbol {
    /// Datum letter (e.g. `"A"`, `"B"`).
    pub label: String,
    /// Anchor point on the datum edge in 2D view coordinates.
    pub anchor: [f64; 2],
    /// Center of the datum tag box in 2D view coordinates.
    pub tag_pos: [f64; 2],
}

impl DatumSymbol {
    /// Validate coordinates and datum label.
    pub fn validate(&self) -> Result<(), String> {
        if !self.anchor[0].is_finite()
            || !self.anchor[1].is_finite()
            || !self.tag_pos[0].is_finite()
            || !self.tag_pos[1].is_finite()
        {
            return Err("datum symbol contains non-finite coordinates".to_owned());
        }
        if self.label.trim().is_empty() {
            return Err("datum symbol label cannot be empty".to_owned());
        }
        Ok(())
    }
}

/// Tolerance overrides and GD&T annotations attached to a single projected drawing view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewGdtAnnotations {
    /// Extra toleranced dimensions appended alongside `DrawingAnnotations::dimensions`.
    pub toleranced_dimensions: Vec<TolerancedDimension>,
    /// Tolerance specs attached by index to existing `DrawingAnnotations::dimensions` entries.
    pub dimension_tolerances: Vec<(usize, DimensionalTolerance)>,
    /// GD&T feature control frames on this view.
    pub feature_control_frames: Vec<FeatureControlFrame>,
    /// Datum feature tags (`[A]`, `[B]`) on this view.
    pub datums: Vec<DatumSymbol>,
    /// Standards-based AWS A2.4 / ISO 2553 weld callout symbols on this view.
    pub weld_symbols: Vec<crate::weld_symbol::PlacedWeldSymbol>,
}

impl ViewGdtAnnotations {
    /// Resolve all effective dimensions (`base` dimensions with tolerance overrides plus extra
    /// `toleranced_dimensions`) in deterministic display order.
    pub fn effective_dimensions(
        &self,
        base: Option<&DrawingAnnotations>,
    ) -> Vec<TolerancedDimension> {
        let mut out = Vec::new();
        if let Some(ann) = base {
            for (idx, dim) in ann.dimensions.iter().enumerate() {
                let tol = self
                    .dimension_tolerances
                    .iter()
                    .rev()
                    .find(|(i, _)| *i == idx)
                    .map(|(_, t)| *t);
                out.push(TolerancedDimension {
                    dimension: dim.clone(),
                    tolerance: tol,
                });
            }
        }
        out.extend(self.toleranced_dimensions.iter().cloned());
        out
    }

    /// True when no tolerance overrides, GD&T frames, datums, or weld symbols are attached.
    pub fn is_empty(&self) -> bool {
        self.toleranced_dimensions.is_empty()
            && self.dimension_tolerances.is_empty()
            && self.feature_control_frames.is_empty()
            && self.datums.is_empty()
            && self.weld_symbols.is_empty()
    }
}

/// Sheet-wide tolerance and GD&T overlay keyed by orthographic/section view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawingGdtOverlay {
    pub front: ViewGdtAnnotations,
    pub top: ViewGdtAnnotations,
    pub right: ViewGdtAnnotations,
    pub section: ViewGdtAnnotations,
}

impl DrawingGdtOverlay {
    /// True when all views carry zero tolerance/GD&T overlay items.
    pub fn is_empty(&self) -> bool {
        self.front.is_empty()
            && self.top.is_empty()
            && self.right.is_empty()
            && self.section.is_empty()
    }
}
