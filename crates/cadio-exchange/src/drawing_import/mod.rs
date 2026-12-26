//! Pure-Rust 2D Engineering Drawing Import (`DXF R12 AC1009`, `DXF R2010 AC1024`, and `SVG 1.1`).
//!
//! Loads existing 2D engineering drawings into a neutral Cadio [`DrawingSheet`], preserving
//! layers, linetypes, 2D entities, dimensions, callouts, and title-block metadata while
//! emitting a deterministic [`DrawingImportReport`] accounting for every preserved,
//! approximated, and unmapped entity. Proprietary `.dwg` files are refused upfront by name.

pub mod dxf_sheet;
pub mod svg_sheet;
mod svg_transform;

use std::path::Path;

use cadio_model::drawing::LinetypeSemantic;
use cadio_model::{DrawingImportError, DrawingImportReport, DrawingSheet, Unit};

pub use dxf_sheet::import_dxf_drawing_str;
pub use svg_sheet::import_svg_drawing_str;

/// Default chord tolerance in millimetres when tessellating cubic splines / Bézier curves
/// into 2D sheet polylines.
pub const DEFAULT_DRAWING_CHORD_TOLERANCE_MM: f64 = 0.05;

/// Import an existing 2D engineering drawing (`.dxf` or `.svg`) from `path` into a neutral
/// Cadio [`DrawingSheet`] alongside a deterministic [`DrawingImportReport`].
///
/// Refuses proprietary `.dwg` files (by extension or binary `AC10xx` header) upfront with
/// `DrawingImportError::UnsupportedFormat("DWG")`.
pub fn import_drawing(
    path: &Path,
    target_unit: Unit,
    chord_tolerance_mm: Option<f64>,
) -> Result<(DrawingSheet, DrawingImportReport), DrawingImportError> {
    if path.as_os_str().is_empty() {
        return Err(DrawingImportError::Io(
            "drawing import path must not be empty".to_owned(),
        ));
    }
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "dwg" {
        return Err(DrawingImportError::UnsupportedFormat("DWG".to_owned()));
    }
    let bytes = std::fs::read(path)
        .map_err(|err| DrawingImportError::Io(format!("{}: {err}", path.display())))?;
    import_drawing_bytes(&bytes, Some(&ext), target_unit, chord_tolerance_mm)
}

/// Import an existing 2D engineering drawing from raw bytes and an optional file extension hint.
pub fn import_drawing_bytes(
    bytes: &[u8],
    extension_hint: Option<&str>,
    target_unit: Unit,
    chord_tolerance_mm: Option<f64>,
) -> Result<(DrawingSheet, DrawingImportReport), DrawingImportError> {
    let chord_tol = validate_chord_tol(chord_tolerance_mm)?;
    if let Some(ext) = extension_hint {
        let lower = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        if lower == "dwg" {
            return Err(DrawingImportError::UnsupportedFormat("DWG".to_owned()));
        }
    }
    if looks_like_binary_dwg(bytes) {
        return Err(DrawingImportError::UnsupportedFormat("DWG".to_owned()));
    }

    let text = std::str::from_utf8(bytes).map_err(|_| DrawingImportError::Malformed {
        line: 1,
        what: "2D drawing file is not valid UTF-8/ASCII text".to_owned(),
    })?;

    let ext_lower = extension_hint.map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase());
    match ext_lower.as_deref() {
        Some("dxf") => import_dxf_drawing_str(text, target_unit, Some(chord_tol)),
        Some("svg") => import_svg_drawing_str(text, target_unit, Some(chord_tol)),
        Some(other) if !other.is_empty() => Err(DrawingImportError::UnsupportedFormat(
            other.to_ascii_uppercase(),
        )),
        _ => {
            let trimmed = text.trim_start();
            if trimmed.starts_with('<') {
                import_svg_drawing_str(text, target_unit, Some(chord_tol))
            } else {
                import_dxf_drawing_str(text, target_unit, Some(chord_tol))
            }
        }
    }
}

pub(crate) fn validate_chord_tol(
    chord_tolerance_mm: Option<f64>,
) -> Result<f64, DrawingImportError> {
    let tol = chord_tolerance_mm.unwrap_or(DEFAULT_DRAWING_CHORD_TOLERANCE_MM);
    if !tol.is_finite() || tol <= 0.0 {
        return Err(DrawingImportError::InvalidSheet(format!(
            "drawing import chord tolerance must be finite and positive, got {tol}"
        )));
    }
    Ok(tol)
}

fn looks_like_binary_dwg(bytes: &[u8]) -> bool {
    if bytes.len() >= 6
        && &bytes[0..4] == b"AC10"
        && bytes[4].is_ascii_digit()
        && bytes[5].is_ascii_digit()
    {
        // ASCII DXF starts with group code "0" / whitespace, whereas binary DWG starts directly with "AC10xx".
        return true;
    }
    false
}

/// Classify a DXF/SVG linetype name or stroke pattern into Cadio's [`LinetypeSemantic`].
pub(crate) fn classify_linetype(
    layer_name: &str,
    ltype_name: &str,
    dash_pattern: Option<&str>,
) -> LinetypeSemantic {
    let lt = ltype_name.trim().to_ascii_uppercase();
    let ly = layer_name.trim().to_ascii_uppercase();

    if ly.contains("DIM") {
        return LinetypeSemantic::Dimension;
    }
    if ly.contains("HATCH") {
        return LinetypeSemantic::Hatch;
    }
    if ly.contains("CALLOUT") || ly.contains("BALLOON") || ly.contains("LEADER") {
        return LinetypeSemantic::Callout;
    }
    if lt.contains("CENTER")
        || lt.contains("CENTRE")
        || lt.contains("DASHDOT")
        || lt.contains("PHANTOM")
        || ly.contains("CENTER")
    {
        return LinetypeSemantic::Centerline;
    }
    if lt.contains("HIDDEN") || lt.contains("DASH") || ly.contains("HIDDEN") {
        return LinetypeSemantic::HiddenDashed;
    }
    if let Some(dash) = dash_pattern {
        let nums: Vec<f64> = dash
            .split([',', ' '])
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse::<f64>().ok())
            .collect();
        if nums.len() >= 4 {
            return LinetypeSemantic::Centerline;
        }
        if nums.len() >= 2 {
            return LinetypeSemantic::HiddenDashed;
        }
    }
    LinetypeSemantic::VisibleThick
}

/// Choose a standard [`cadio_model::SheetSize`] matching `[w, h]` in mm (or `Custom`).
pub(crate) fn sheet_size_from_extents(width_mm: f64, height_mm: f64) -> cadio_model::SheetSize {
    let w = width_mm.max(10.0);
    let h = height_mm.max(10.0);
    for (std_size, [sw, sh]) in [
        (cadio_model::SheetSize::A4, [297.0, 210.0]),
        (cadio_model::SheetSize::A3, [420.0, 297.0]),
        (cadio_model::SheetSize::A2, [594.0, 420.0]),
    ] {
        if (w - sw).abs() <= 1.5 && (h - sh).abs() <= 1.5 {
            return std_size;
        }
    }
    cadio_model::SheetSize::Custom {
        width_mm: w,
        height_mm: h,
    }
}
