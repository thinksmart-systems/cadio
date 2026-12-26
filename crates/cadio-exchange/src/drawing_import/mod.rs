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

/// Return `true` when DXF extrusion-direction group codes `210`/`220`/`230` specify a non-`+Z`
/// OCS normal (such as `(0, 0, -1)` mirrored circles/arcs or tilted 3D planes).
pub(crate) fn dxf_has_non_pos_z_ocs(etype: &str, fields: &[(i32, String, usize)]) -> bool {
    if !matches!(
        etype,
        "CIRCLE"
            | "ARC"
            | "LWPOLYLINE"
            | "POLYLINE"
            | "ELLIPSE"
            | "SPLINE"
            | "TEXT"
            | "MTEXT"
            | "DIMENSION"
            | "LEADER"
            | "MLEADER"
    ) {
        return false;
    }
    let (mut ex, mut ey, mut ez) = (None, None, None);
    for (code, val, _) in fields {
        match *code {
            210 => ex = val.trim().parse::<f64>().ok(),
            220 => ey = val.trim().parse::<f64>().ok(),
            230 => ez = val.trim().parse::<f64>().ok(),
            _ => {}
        }
    }
    if ex.is_none() && ey.is_none() && ez.is_none() {
        return false;
    }
    let (x, y, z) = (ex.unwrap_or(0.0), ey.unwrap_or(0.0), ez.unwrap_or(1.0));
    !(x.is_finite() && y.is_finite() && z.is_finite())
        || x.abs() > 1e-6
        || y.abs() > 1e-6
        || z <= 1e-6
}

pub(crate) type RawDxfEntity = (String, usize, Vec<(i32, String, usize)>);

/// Advance `idx_ent` past trailing `VERTEX`/`SEQEND` sub-entities belonging to a skipped `POLYLINE`.
pub(crate) fn dxf_skip_polyline_children(raw_entities: &[RawDxfEntity], idx_ent: &mut usize) {
    while *idx_ent + 1 < raw_entities.len() {
        match raw_entities[*idx_ent + 1].0.as_str() {
            "VERTEX" => *idx_ent += 1,
            "SEQEND" => {
                *idx_ent += 1;
                break;
            }
            _ => break,
        }
    }
}

pub(crate) fn compute_dxf_sheet_size(
    content: &cadio_model::ImportedDrawingContent,
    lim_min: Option<[f64; 2]>,
    lim_max: Option<[f64; 2]>,
    ext_min: Option<[f64; 2]>,
    ext_max: Option<[f64; 2]>,
    to_mm: f64,
) -> (f64, f64) {
    if let (Some(lo), Some(hi)) = (lim_min, lim_max) {
        let w = (hi[0] - lo[0]) * to_mm;
        let h = (hi[1] - lo[1]) * to_mm;
        if w > 10.0 && h > 10.0 {
            return (w, h);
        }
    }
    if let (Some(lo), Some(hi)) = (ext_min, ext_max) {
        let w = (hi[0] - lo[0]) * to_mm;
        let h = (hi[1] - lo[1]) * to_mm;
        if w > 10.0 && h > 10.0 {
            return (w, h);
        }
    }
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let mut include = |p: [f64; 2]| {
        lo[0] = lo[0].min(p[0]);
        lo[1] = lo[1].min(p[1]);
        hi[0] = hi[0].max(p[0]);
        hi[1] = hi[1].max(p[1]);
    };
    for ent in &content.entities {
        match &ent.curve {
            cadio_model::ImportedCurve2D::Line { start, end } => {
                include(*start);
                include(*end);
            }
            cadio_model::ImportedCurve2D::Circle { center, radius }
            | cadio_model::ImportedCurve2D::Arc { center, radius, .. } => {
                include([center[0] - radius, center[1] - radius]);
                include([center[0] + radius, center[1] + radius]);
            }
            cadio_model::ImportedCurve2D::Polyline { points, .. } => {
                for p in points {
                    include(*p);
                }
            }
        }
    }
    if lo[0].is_finite() && hi[0].is_finite() {
        ((hi[0] - lo[0]).max(20.0), (hi[1] - lo[1]).max(20.0))
    } else {
        (297.0, 210.0)
    }
}

pub(crate) fn aci_to_rgb(aci: i32) -> [u8; 3] {
    match aci {
        1 => [255, 0, 0],
        2 => [255, 255, 0],
        3 => [0, 255, 0],
        4 => [0, 255, 255],
        5 => [0, 0, 255],
        6 => [255, 0, 255],
        8 | 9 => [128, 128, 128],
        _ => [0, 0, 0],
    }
}
