//! Pure-Rust zero-dependency DXF R12 (`AC1009`) writer and reader.
//!
//! Emits and parses ASCII DXF `AC1009` with `$INSUNITS`, `LTYPE` (`CONTINUOUS`,
//! `DASHED`, `CENTER`), `LAYER` (`VISIBLE`, `HIDDEN`, `SILHOUETTE`, `PROFILE`,
//! `CENTER`, `HATCH`), exact `LINE`, `ARC`, `CIRCLE`, `LWPOLYLINE`, and
//! `POLYLINE`/`VERTEX`/`SEQEND` entities, and extracts closed 2D `Profile`s with
//! outer CCW and nested CW holes.

use std::fmt;
use std::path::Path;

use cadio_kernel::hlr::{
    DrawingAnnotations, DrawingDimension, DrawingProjection, EngineeringDrawing, OrthographicSheet,
    ProjectedCurve2D, ProjectedEdgeKind,
};
use cadio_kernel::hlr::{ResolvedAnnotation, ResolvedSheet};
use cadio_model::drawing::{AnnotationGeometry, DrawingError, LinetypeSemantic};
use cadio_model::{Point2, Profile, Segment, Turn, Unit};

use crate::contour2d::{ContourCollector, segments_from_bulge};

/// Standard DXF R12 layer name for visible B-Rep edges.
pub const LAYER_VISIBLE: &str = "VISIBLE";
/// Standard DXF R12 layer name for hidden B-Rep edges.
pub const LAYER_HIDDEN: &str = "HIDDEN";
/// Standard DXF R12 layer name for analytic silhouettes.
pub const LAYER_SILHOUETTE: &str = "SILHOUETTE";
/// Standard DXF R12 layer name for 2D sketch profiles.
pub const LAYER_PROFILE: &str = "PROFILE";
/// Standard DXF R12 layer name for centerlines and symmetry axes.
pub const LAYER_CENTER: &str = "CENTER";
/// Standard DXF R12 layer name for section-cut hatching lines.
pub const LAYER_HATCH: &str = "HATCH";
/// Standard DXF R12 layer name for dimensions and tolerances.
pub const LAYER_DIMENSIONS: &str = "DIMENSIONS";
/// Standard DXF R12 layer name for GD&T feature control frames and datums.
pub const LAYER_GDT: &str = "GDT";
/// DXF R12 layer name for detail and auxiliary view callout boundaries and letters.
pub const LAYER_CALLOUT: &str = "CALLOUT";
/// DXF R12 layer name for the drawing border and the title block.
pub const LAYER_SHEET: &str = "SHEET";

/// The DXF layer a linetype semantic is drawn on.
pub fn layer_for_linetype(linetype: LinetypeSemantic) -> &'static str {
    match linetype {
        LinetypeSemantic::VisibleThick => LAYER_SILHOUETTE,
        LinetypeSemantic::HiddenDashed => LAYER_HIDDEN,
        LinetypeSemantic::Centerline => LAYER_CENTER,
        LinetypeSemantic::Hatch => LAYER_HATCH,
        LinetypeSemantic::Dimension => LAYER_DIMENSIONS,
        LinetypeSemantic::Callout => LAYER_CALLOUT,
    }
}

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

    /// True when no tolerance overrides, GD&T frames, or datums are attached.
    pub fn is_empty(&self) -> bool {
        self.toleranced_dimensions.is_empty()
            && self.dimension_tolerances.is_empty()
            && self.feature_control_frames.is_empty()
            && self.datums.is_empty()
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

pub(crate) fn dxf_ascii_sanitize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\u{00D8}' => out.push_str("%%c"),
            '\u{00B1}' => out.push_str("+/-"),
            ' '..='~' => out.push(ch),
            _ => out.push('?'),
        }
    }
    out
}

/// One layer table record parsed from a DXF R12 file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DxfLayer {
    pub name: String,
    pub linetype: String,
    pub color: i32,
}

/// One vertex of a DXF `LWPOLYLINE` or `POLYLINE` entity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DxfPolylineVertex {
    pub x: f64,
    pub y: f64,
    /// Tangent of one-fourth the included arc angle (`0.0` for a straight segment).
    pub bulge: f64,
}

/// One 2D entity parsed from the DXF `ENTITIES` section.
#[derive(Clone, Debug, PartialEq)]
pub enum DxfEntity {
    Line {
        layer: String,
        start: [f64; 2],
        end: [f64; 2],
    },
    Arc {
        layer: String,
        center: [f64; 2],
        radius: f64,
        start_angle_deg: f64,
        end_angle_deg: f64,
    },
    Circle {
        layer: String,
        center: [f64; 2],
        radius: f64,
    },
    LwPolyline {
        layer: String,
        closed: bool,
        vertices: Vec<DxfPolylineVertex>,
    },
    Polyline {
        layer: String,
        closed: bool,
        vertices: Vec<DxfPolylineVertex>,
    },
    Text {
        layer: String,
        position: [f64; 2],
        height: f64,
        text: String,
    },
}

impl DxfEntity {
    /// The layer name this entity belongs to.
    pub fn layer(&self) -> &str {
        match self {
            Self::Line { layer, .. }
            | Self::Arc { layer, .. }
            | Self::Circle { layer, .. }
            | Self::LwPolyline { layer, .. }
            | Self::Polyline { layer, .. }
            | Self::Text { layer, .. } => layer,
        }
    }
}

/// A parsed DXF R12 drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct DxfDrawing {
    pub acad_version: String,
    pub unit: Option<Unit>,
    pub linetypes: Vec<String>,
    pub layers: Vec<DxfLayer>,
    pub entities: Vec<DxfEntity>,
}

/// Why a DXF file could not be written, parsed, or converted into 2D profiles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DxfError {
    /// File system error.
    Io(String),
    /// Malformed group code or record syntax at a line number.
    Malformed { line: usize, what: String },
    /// An entity type outside the supported 2D DXF subset.
    UnsupportedEntity { entity: String, line: usize },
    /// Contours could not be chained into valid closed `Profile`s.
    InvalidProfile(String),
}

impl fmt::Display for DxfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(what) | Self::InvalidProfile(what) => f.write_str(what),
            Self::Malformed { line, what } => write!(f, "line {line}: {what}"),
            Self::UnsupportedEntity { entity, line } => {
                write!(f, "line {line}: unsupported DXF entity `{entity}`")
            }
        }
    }
}

impl std::error::Error for DxfError {}

/// Write a `DrawingProjection` as DXF R12 (`AC1009`) to `path`.
pub fn write_dxf_projection(
    proj: &DrawingProjection,
    unit: Unit,
    path: &Path,
) -> Result<(), DxfError> {
    let text = dxf_projection_text(proj, unit);
    std::fs::write(path, text).map_err(|error| DxfError::Io(format!("{}: {error}", path.display())))
}

/// Render a `DrawingProjection` to an ASCII DXF R12 (`AC1009`) string.
pub fn dxf_projection_text(proj: &DrawingProjection, unit: Unit) -> String {
    let mut entities = Vec::with_capacity(proj.segments.len());
    for seg in &proj.segments {
        let layer = layer_for_kind(seg.kind);
        entities.push(curve_to_dxf_entity(seg.curve, layer, [0.0, 0.0]));
    }
    render_dxf(unit, &entities)
}

/// Write a 2D `Profile` (outer boundary and holes) as DXF R12 (`AC1009`) to `path`.
pub fn write_dxf_profile(profile: &Profile, unit: Unit, path: &Path) -> Result<(), DxfError> {
    let text = dxf_profile_text(profile, unit);
    std::fs::write(path, text).map_err(|error| DxfError::Io(format!("{}: {error}", path.display())))
}

/// Render a 2D `Profile` (outer boundary and holes) to an ASCII DXF R12 (`AC1009`) string.
pub fn dxf_profile_text(profile: &Profile, unit: Unit) -> String {
    let mut entities = Vec::new();
    for loop_ in profile.loops() {
        for &seg in loop_ {
            entities.push(profile_segment_to_dxf(seg, LAYER_PROFILE));
        }
    }
    render_dxf(unit, &entities)
}

/// Write a 4-view third-angle `OrthographicSheet` as DXF R12 (`AC1009`) to `path`.
pub fn write_dxf_sheet(sheet: &OrthographicSheet, unit: Unit, path: &Path) -> Result<(), DxfError> {
    let text = dxf_sheet_text(sheet, unit);
    std::fs::write(path, text).map_err(|error| DxfError::Io(format!("{}: {error}", path.display())))
}

/// Render a 4-view third-angle `OrthographicSheet` to an ASCII DXF R12 (`AC1009`) string.
///
/// Places `front` at bottom-left, `top` above `front`, `right` to the right of `front`,
/// and `iso` at top-right so third-angle alignment holds without overlapping.
pub fn dxf_sheet_text(sheet: &OrthographicSheet, unit: Unit) -> String {
    let views = [&sheet.front, &sheet.top, &sheet.right, &sheet.iso];
    let left_col_w = sheet.front.bounds_size()[0].max(sheet.top.bounds_size()[0]);
    let right_col_w = sheet.right.bounds_size()[0].max(sheet.iso.bounds_size()[0]);
    let bottom_row_h = sheet.front.bounds_size()[1].max(sheet.right.bounds_size()[1]);
    let top_row_h = sheet.top.bounds_size()[1].max(sheet.iso.bounds_size()[1]);
    let max_span = left_col_w.max(right_col_w).max(bottom_row_h).max(top_row_h);
    let gap = (max_span * 0.35).max(10.0);

    // Bottom row Y-range: [0, bottom_row_h]; top row Y-range: [bottom_row_h + gap, ...].
    // Left col X-range: [0, left_col_w]; right col X-range: [left_col_w + gap, ...].
    let offsets = [
        view_offset(&sheet.front, 0.0, 0.0, left_col_w, bottom_row_h),
        view_offset(&sheet.top, 0.0, bottom_row_h + gap, left_col_w, top_row_h),
        view_offset(
            &sheet.right,
            left_col_w + gap,
            0.0,
            right_col_w,
            bottom_row_h,
        ),
        view_offset(
            &sheet.iso,
            left_col_w + gap,
            bottom_row_h + gap,
            right_col_w,
            top_row_h,
        ),
    ];

    let mut entities = Vec::new();
    for (view, offset) in views.iter().zip(offsets) {
        for seg in &view.segments {
            entities.push(curve_to_dxf_entity(
                seg.curve,
                layer_for_kind(seg.kind),
                offset,
            ));
        }
    }
    render_dxf(unit, &entities)
}

/// Write a complete `EngineeringDrawing` with tolerance and GD&T annotations as DXF R12 (`AC1009`) to `path`.
pub fn write_dxf_engineering_drawing_annotated(
    drawing: &EngineeringDrawing,
    overlay: &DrawingGdtOverlay,
    unit: Unit,
    path: &Path,
) -> Result<(), DxfError> {
    let text = dxf_engineering_drawing_annotated_text(drawing, overlay, unit);
    std::fs::write(path, text).map_err(|error| DxfError::Io(format!("{}: {error}", path.display())))
}

/// Render a complete `EngineeringDrawing` to an ASCII DXF R12 (`AC1009`) string.
pub fn dxf_engineering_drawing_text(drawing: &EngineeringDrawing, unit: Unit) -> String {
    dxf_engineering_drawing_annotated_text(drawing, &DrawingGdtOverlay::default(), unit)
}

/// Render a complete `EngineeringDrawing` with dimensional tolerances and GD&T feature control
/// frames to a 7-bit ASCII DXF R12 (`AC1009`) string.
pub fn dxf_engineering_drawing_annotated_text(
    drawing: &EngineeringDrawing,
    overlay: &DrawingGdtOverlay,
    unit: Unit,
) -> String {
    let sheet = &drawing.sheet;
    let left_col_w = sheet.front.bounds_size()[0].max(sheet.top.bounds_size()[0]);
    let right_col_w = sheet.right.bounds_size()[0].max(sheet.iso.bounds_size()[0]);
    let bottom_row_h = sheet.front.bounds_size()[1].max(sheet.right.bounds_size()[1]);
    let top_row_h = sheet.top.bounds_size()[1].max(sheet.iso.bounds_size()[1]);
    let sec_w = drawing
        .section
        .as_ref()
        .map_or(0.0, |sec| sec.bounds_size()[0]);
    let sec_h = drawing
        .section
        .as_ref()
        .map_or(0.0, |sec| sec.bounds_size()[1]);
    let max_span = left_col_w
        .max(right_col_w)
        .max(bottom_row_h)
        .max(top_row_h)
        .max(sec_w)
        .max(sec_h);
    let gap = (max_span * 0.45).max(16.0);

    let front_off = view_offset(&sheet.front, 0.0, 0.0, left_col_w, bottom_row_h);
    let top_off = view_offset(&sheet.top, 0.0, bottom_row_h + gap, left_col_w, top_row_h);
    let right_off = view_offset(
        &sheet.right,
        left_col_w + gap,
        0.0,
        right_col_w,
        bottom_row_h,
    );
    let iso_off = view_offset(
        &sheet.iso,
        left_col_w + gap,
        bottom_row_h + gap,
        right_col_w,
        top_row_h,
    );

    let mut entities = Vec::new();
    let mut emit_view = |proj: &DrawingProjection,
                         base_ann: Option<&DrawingAnnotations>,
                         gdt_ann: Option<&ViewGdtAnnotations>,
                         offset: [f64; 2]| {
        for seg in &proj.segments {
            entities.push(curve_to_dxf_entity(
                seg.curve,
                layer_for_kind(seg.kind),
                offset,
            ));
        }
        let text_h = (max_span * 0.045).clamp(1.8, 4.5);
        let default_gdt = ViewGdtAnnotations::default();
        let gdt = gdt_ann.unwrap_or(&default_gdt);
        for tdim in gdt.effective_dimensions(base_ann) {
            emit_dxf_toleranced_dim(&tdim, offset, text_h, &mut entities);
        }
        for fcf in &gdt.feature_control_frames {
            emit_dxf_fcf(fcf, offset, text_h, &mut entities);
        }
        for datum in &gdt.datums {
            emit_dxf_datum(datum, offset, text_h, &mut entities);
        }
    };

    emit_view(
        &sheet.front,
        Some(&drawing.front_annotations),
        Some(&overlay.front),
        front_off,
    );
    emit_view(
        &sheet.top,
        Some(&drawing.top_annotations),
        Some(&overlay.top),
        top_off,
    );
    emit_view(
        &sheet.right,
        Some(&drawing.right_annotations),
        Some(&overlay.right),
        right_off,
    );
    emit_view(&sheet.iso, None, None, iso_off);
    if let Some(sec) = &drawing.section {
        let sec_off = view_offset(
            sec,
            left_col_w + right_col_w + 2.0 * gap,
            bottom_row_h + gap,
            sec_w.max(10.0),
            top_row_h.max(sec_h),
        );
        emit_view(
            sec,
            drawing.section_annotations.as_ref(),
            Some(&overlay.section),
            sec_off,
        );
    }

    render_dxf(unit, &entities)
}

/// Why a resolved sheet could not be written as DXF.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DxfSheetError {
    /// The sheet states geometry the writer refuses.
    Invalid(String),
}

impl fmt::Display for DxfSheetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for DxfSheetError {}

impl From<DrawingError> for DxfSheetError {
    fn from(err: DrawingError) -> Self {
        Self::Invalid(err.to_string())
    }
}

/// Write a resolved drawing sheet as DXF R12 (`AC1009`) to `path`.
pub fn write_dxf_resolved_sheet(sheet: &ResolvedSheet, path: &Path) -> Result<(), DxfError> {
    let text = dxf_resolved_sheet_text(sheet).map_err(|err| match err {
        DxfSheetError::Invalid(what) => DxfError::InvalidProfile(what),
    })?;
    std::fs::write(path, text).map_err(|error| DxfError::Io(format!("{}: {error}", path.display())))
}

/// The title block rectangle in sheet millimetres: lower-left `x`, `y`, then width and height.
fn title_block_box(width_mm: f64, height_mm: f64) -> (f64, f64, f64, f64) {
    let w = (width_mm * 0.42).clamp(60.0, 180.0);
    let h = (height_mm * 0.14).clamp(20.0, 46.0);
    (width_mm - w - 4.0, 4.0, w, h)
}

/// One curve as a DXF entity in sheet millimetres: the model curve is scaled, never re-derived.
fn sheet_curve_to_entity(curve: ProjectedCurve2D, layer: &str, scale: f64) -> DxfEntity {
    match curve {
        ProjectedCurve2D::Line { start, end } => DxfEntity::Line {
            layer: layer.to_owned(),
            start: [start[0] * scale, start[1] * scale],
            end: [end[0] * scale, end[1] * scale],
        },
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => {
            let (from, to) = if ccw {
                (start_angle.to_degrees(), end_angle.to_degrees())
            } else {
                (end_angle.to_degrees(), start_angle.to_degrees())
            };
            DxfEntity::Arc {
                layer: layer.to_owned(),
                center: [center[0] * scale, center[1] * scale],
                radius: radius * scale,
                start_angle_deg: normalize_deg(from),
                end_angle_deg: normalize_deg(to),
            }
        }
        ProjectedCurve2D::Circle { center, radius } => DxfEntity::Circle {
            layer: layer.to_owned(),
            center: [center[0] * scale, center[1] * scale],
            radius: radius * scale,
        },
    }
}

fn sheet_line(from: [f64; 2], to: [f64; 2], layer: &str, scale: f64) -> DxfEntity {
    DxfEntity::Line {
        layer: layer.to_owned(),
        start: [from[0] * scale, from[1] * scale],
        end: [to[0] * scale, to[1] * scale],
    }
}

fn sheet_text(at: [f64; 2], height: f64, text: &str, layer: &str, scale: f64) -> DxfEntity {
    DxfEntity::Text {
        layer: layer.to_owned(),
        position: [at[0] * scale, at[1] * scale],
        height: height * scale,
        text: text.to_owned(),
    }
}

/// Render a resolved drawing sheet to an ASCII DXF R12 (`AC1009`) string.
///
/// Every curve carries the layer of its [`LinetypeSemantic`], and annotations are drawn as
/// dimension geometry with their tolerance text and datum flags in exact sheet millimetres.
pub fn dxf_resolved_sheet_text(sheet: &ResolvedSheet) -> Result<String, DxfSheetError> {
    if !sheet.size_mm.iter().all(|v| v.is_finite() && *v > 0.0) {
        return Err(DxfSheetError::Invalid(
            "resolved sheet size must be finite and positive".to_owned(),
        ));
    }
    for view in &sheet.views {
        let (lo, hi) = view.bounds_mm;
        if !lo.iter().chain(hi.iter()).all(|v| v.is_finite()) {
            return Err(DxfSheetError::Invalid(format!(
                "view `{}` states non-finite bounds",
                view.name
            )));
        }
    }

    // A resolved sheet is stated in millimetres; `$INSUNITS` says so and no scale is applied.
    let scale = 1.0;
    let [width_mm, height_mm] = sheet.size_mm;
    let text_h = (height_mm * 0.008).clamp(2.2, 3.6);
    let mut entities = Vec::new();

    // Sheet border.
    for (from, to) in [
        ([0.0, 0.0], [width_mm, 0.0]),
        ([width_mm, 0.0], [width_mm, height_mm]),
        ([width_mm, height_mm], [0.0, height_mm]),
        ([0.0, height_mm], [0.0, 0.0]),
    ] {
        entities.push(sheet_line(from, to, LAYER_SHEET, scale));
    }

    // Title block frame, a rule between its rows, and its stated metadata.
    let (tb_x, tb_y, tb_w, tb_h) = title_block_box(width_mm, height_mm);
    for (from, to) in [
        ([tb_x, tb_y], [tb_x + tb_w, tb_y]),
        ([tb_x + tb_w, tb_y], [tb_x + tb_w, tb_y + tb_h]),
        ([tb_x + tb_w, tb_y + tb_h], [tb_x, tb_y + tb_h]),
        ([tb_x, tb_y + tb_h], [tb_x, tb_y]),
        ([tb_x, tb_y + tb_h * 0.5], [tb_x + tb_w, tb_y + tb_h * 0.5]),
    ] {
        entities.push(sheet_line(from, to, LAYER_SHEET, scale));
    }
    entities.push(sheet_text(
        [tb_x + 3.0, tb_y + tb_h * 0.62],
        text_h * 1.15,
        &sheet.title_block.title,
        LAYER_SHEET,
        scale,
    ));
    entities.push(sheet_text(
        [tb_x + 3.0, tb_y + tb_h * 0.16],
        text_h,
        &sheet.title_block.part_number,
        LAYER_SHEET,
        scale,
    ));
    let revision = format!(
        "{} {} | {}",
        sheet.title_block.revision, sheet.title_block.unit_label, sheet.title_block.scale_label
    );
    entities.push(sheet_text(
        [tb_x + tb_w * 0.55, tb_y + tb_h * 0.16],
        text_h * 0.85,
        &revision,
        LAYER_SHEET,
        scale,
    ));

    for view in &sheet.views {
        for curve in &view.curves {
            entities.push(sheet_curve_to_entity(
                curve.curve,
                layer_for_linetype(curve.linetype),
                scale,
            ));
        }
        for callout in &view.callouts {
            for curve in &callout.boundary {
                entities.push(sheet_curve_to_entity(*curve, LAYER_CALLOUT, scale));
            }
            entities.push(sheet_line(
                callout.attach,
                callout.label_anchor,
                LAYER_CALLOUT,
                scale,
            ));
            entities.push(sheet_text(
                [
                    callout.label_anchor[0],
                    callout.label_anchor[1] + text_h * 0.4,
                ],
                text_h,
                &callout.label,
                LAYER_CALLOUT,
                scale,
            ));
        }
        entities.push(sheet_text(
            [view.bounds_mm.0[0], view.bounds_mm.0[1] - text_h * 2.2],
            text_h * 1.1,
            &view.label,
            LAYER_CALLOUT,
            scale,
        ));
        for annotation in &view.annotations {
            emit_dxf_resolved_annotation(annotation, text_h, scale, &mut entities);
        }
    }
    Ok(render_dxf(Unit::Millimetre, &entities))
}

fn emit_dxf_resolved_annotation(
    annotation: &ResolvedAnnotation,
    text_h: f64,
    scale: f64,
    entities: &mut Vec<DxfEntity>,
) {
    let layer = match annotation.linetype {
        LinetypeSemantic::Centerline => LAYER_CENTER,
        _ => LAYER_DIMENSIONS,
    };
    let mut label_at = None;
    match &annotation.geometry {
        AnnotationGeometry::Linear {
            start_mm,
            end_mm,
            offset_mm,
            ..
        } => {
            let dx = end_mm[0] - start_mm[0];
            let dy = end_mm[1] - start_mm[1];
            let len = dx.hypot(dy);
            if len > 1e-9 {
                let nx = -dy / len;
                let ny = dx / len;
                let dist = (offset_mm[0] - start_mm[0]) * nx + (offset_mm[1] - start_mm[1]) * ny;
                let p1 = [start_mm[0] + nx * dist, start_mm[1] + ny * dist];
                let p2 = [end_mm[0] + nx * dist, end_mm[1] + ny * dist];
                let sign = if dist >= 0.0 { 1.0 } else { -1.0 };
                entities.push(sheet_line(
                    [start_mm[0] + nx * sign * 0.6, start_mm[1] + ny * sign * 0.6],
                    [p1[0] + nx * sign * 1.4, p1[1] + ny * sign * 1.4],
                    layer,
                    scale,
                ));
                entities.push(sheet_line(
                    [end_mm[0] + nx * sign * 0.6, end_mm[1] + ny * sign * 0.6],
                    [p2[0] + nx * sign * 1.4, p2[1] + ny * sign * 1.4],
                    layer,
                    scale,
                ));
                entities.push(sheet_line(p1, p2, layer, scale));
                label_at = Some([
                    0.5 * (p1[0] + p2[0]) + nx * sign * 1.6,
                    0.5 * (p1[1] + p2[1]) + ny * sign * 1.6,
                ]);
            }
        }
        AnnotationGeometry::Diameter {
            center_mm,
            radius_mm,
            leader_angle,
            ..
        } => {
            if *radius_mm > 1e-6 {
                let dir = [leader_angle.cos(), leader_angle.sin()];
                let rim = [
                    center_mm[0] + radius_mm * dir[0],
                    center_mm[1] + radius_mm * dir[1],
                ];
                let knee = [
                    center_mm[0] + (radius_mm + text_h * 2.4) * dir[0],
                    center_mm[1] + (radius_mm + text_h * 2.4) * dir[1],
                ];
                let sign = if dir[0] < -1e-9 { -1.0 } else { 1.0 };
                let shelf = [knee[0] + sign * text_h * 4.0, knee[1]];
                entities.push(sheet_line(rim, knee, layer, scale));
                entities.push(sheet_line(knee, shelf, layer, scale));
                label_at = Some([knee[0] + sign * text_h * 0.4, knee[1] + text_h * 0.6]);
            }
        }
        AnnotationGeometry::Radius {
            center_mm,
            radius_mm,
            leader_angle,
            ..
        } => {
            let dir = [leader_angle.cos(), leader_angle.sin()];
            let rim = [
                center_mm[0] + radius_mm * dir[0],
                center_mm[1] + radius_mm * dir[1],
            ];
            let knee = [
                center_mm[0] + (radius_mm + text_h * 2.6) * dir[0],
                center_mm[1] + (radius_mm + text_h * 2.6) * dir[1],
            ];
            entities.push(sheet_line(rim, knee, layer, scale));
            label_at = Some([knee[0] + text_h * 0.6, knee[1] + text_h * 0.6]);
        }
        AnnotationGeometry::Angular {
            vertex_mm,
            start_mm,
            end_mm,
            ..
        } => {
            entities.push(sheet_line(*vertex_mm, *start_mm, layer, scale));
            entities.push(sheet_line(*vertex_mm, *end_mm, layer, scale));
            let radius = (start_mm[0] - vertex_mm[0]).hypot(start_mm[1] - vertex_mm[1]) * 0.6;
            entities.push(DxfEntity::Arc {
                layer: layer.to_owned(),
                center: [vertex_mm[0] * scale, vertex_mm[1] * scale],
                radius: radius * scale,
                start_angle_deg: normalize_deg(
                    (start_mm[1] - vertex_mm[1])
                        .atan2(start_mm[0] - vertex_mm[0])
                        .to_degrees(),
                ),
                end_angle_deg: normalize_deg(
                    (end_mm[1] - vertex_mm[1])
                        .atan2(end_mm[0] - vertex_mm[0])
                        .to_degrees(),
                ),
            });
            label_at = Some([
                0.5 * (start_mm[0] + end_mm[0]),
                0.5 * (start_mm[1] + end_mm[1]),
            ]);
        }
        AnnotationGeometry::Chamfer {
            start_mm, end_mm, ..
        } => {
            entities.push(sheet_line(*start_mm, *end_mm, layer, scale));
            label_at = Some([
                0.5 * (start_mm[0] + end_mm[0]),
                0.5 * (start_mm[1] + end_mm[1]),
            ]);
        }
        AnnotationGeometry::CenterMark {
            center_mm,
            radius_mm,
        } => {
            for (dx, dy) in [(1.0, 0.0), (0.0, 1.0)] {
                entities.push(sheet_line(
                    [center_mm[0] - dx * radius_mm, center_mm[1] - dy * radius_mm],
                    [center_mm[0] + dx * radius_mm, center_mm[1] + dy * radius_mm],
                    LAYER_CENTER,
                    scale,
                ));
            }
        }
        AnnotationGeometry::LeaderNote {
            anchor_mm,
            knee_mm,
            text,
        } => {
            entities.push(sheet_line(*anchor_mm, *knee_mm, layer, scale));
            entities.push(sheet_text(
                [knee_mm[0] + text_h * 0.4, knee_mm[1] + text_h * 0.4],
                text_h,
                text,
                LAYER_DIMENSIONS,
                scale,
            ));
        }
    }

    if let Some(at) = label_at {
        let label =
            cadio_kernel::hlr::annotation_label(&annotation.geometry, annotation.tolerance, false);
        if !label.trim().is_empty() {
            entities.push(sheet_text(at, text_h, &label, LAYER_DIMENSIONS, scale));
        }
    }

    for datum in &annotation.datums {
        entities.push(sheet_line(datum.anchor_mm, datum.tag_mm, LAYER_GDT, scale));
        entities.push(DxfEntity::LwPolyline {
            layer: LAYER_GDT.to_owned(),
            closed: true,
            vertices: [
                [datum.tag_mm[0] - text_h, datum.tag_mm[1] - text_h],
                [datum.tag_mm[0] + text_h, datum.tag_mm[1] - text_h],
                [datum.tag_mm[0] + text_h, datum.tag_mm[1] + text_h],
                [datum.tag_mm[0] - text_h, datum.tag_mm[1] + text_h],
            ]
            .into_iter()
            .map(|p| DxfPolylineVertex {
                x: p[0] * scale,
                y: p[1] * scale,
                bulge: 0.0,
            })
            .collect(),
        });
        entities.push(sheet_text(
            [
                datum.tag_mm[0] - text_h * 0.45,
                datum.tag_mm[1] - text_h * 0.5,
            ],
            text_h,
            &datum.label.to_string(),
            LAYER_GDT,
            scale,
        ));
    }
}

fn emit_dxf_toleranced_dim(
    tdim: &TolerancedDimension,
    offset: [f64; 2],
    text_h: f64,
    entities: &mut Vec<DxfEntity>,
) {
    let shift = |p: [f64; 2]| [p[0] + offset[0], p[1] + offset[1]];
    match &tdim.dimension {
        DrawingDimension::Centerline { start, end } => {
            entities.push(DxfEntity::Line {
                layer: LAYER_CENTER.to_owned(),
                start: shift(*start),
                end: shift(*end),
            });
        }
        DrawingDimension::Linear {
            start,
            end,
            offset_pos,
            ..
        } => {
            let s = shift(*start);
            let e = shift(*end);
            let o = shift(*offset_pos);
            let dx = e[0] - s[0];
            let dy = e[1] - s[1];
            let len = dx.hypot(dy);
            if len <= 1e-9 {
                return;
            }
            let nx = -dy / len;
            let ny = dx / len;
            let dist = (o[0] - s[0]) * nx + (o[1] - s[1]) * ny;
            let p1 = [s[0] + nx * dist, s[1] + ny * dist];
            let p2 = [e[0] + nx * dist, e[1] + ny * dist];
            let sign = if dist >= 0.0 { 1.0 } else { -1.0 };
            entities.push(DxfEntity::Line {
                layer: LAYER_DIMENSIONS.to_owned(),
                start: [s[0] + nx * sign * 0.5, s[1] + ny * sign * 0.5],
                end: [p1[0] + nx * sign * 1.0, p1[1] + ny * sign * 1.0],
            });
            entities.push(DxfEntity::Line {
                layer: LAYER_DIMENSIONS.to_owned(),
                start: [e[0] + nx * sign * 0.5, e[1] + ny * sign * 0.5],
                end: [p2[0] + nx * sign * 1.0, p2[1] + ny * sign * 1.0],
            });
            entities.push(DxfEntity::Line {
                layer: LAYER_DIMENSIONS.to_owned(),
                start: p1,
                end: p2,
            });
            if let Some(label) = tdim.display_ascii_label() {
                entities.push(DxfEntity::Text {
                    layer: LAYER_DIMENSIONS.to_owned(),
                    position: [
                        0.5 * (p1[0] + p2[0]) + nx * sign * text_h * 0.8,
                        0.5 * (p1[1] + p2[1]) + ny * sign * text_h * 0.8,
                    ],
                    height: text_h,
                    text: label,
                });
            }
        }
        DrawingDimension::Diameter {
            center,
            radius,
            leader_angle,
            ..
        } => {
            if *radius <= 1e-6 {
                return;
            }
            let c = shift(*center);
            let dir_x = leader_angle.cos();
            let dir_y = leader_angle.sin();
            let rim = [c[0] + *radius * dir_x, c[1] + *radius * dir_y];
            let knee = [
                c[0] + (*radius + text_h * 1.8) * dir_x,
                c[1] + (*radius + text_h * 1.8) * dir_y,
            ];
            let sign = if dir_x >= 0.0 { 1.0 } else { -1.0 };
            let shelf = [knee[0] + sign * text_h * 5.0, knee[1]];
            entities.push(DxfEntity::Line {
                layer: LAYER_DIMENSIONS.to_owned(),
                start: rim,
                end: knee,
            });
            entities.push(DxfEntity::Line {
                layer: LAYER_DIMENSIONS.to_owned(),
                start: knee,
                end: shelf,
            });
            if let Some(label) = tdim.display_ascii_label() {
                entities.push(DxfEntity::Text {
                    layer: LAYER_DIMENSIONS.to_owned(),
                    position: [knee[0].min(shelf[0]) + text_h * 0.2, knee[1] + text_h * 0.3],
                    height: text_h,
                    text: label,
                });
            }
        }
    }
}

fn emit_dxf_box(x: f64, y: f64, w: f64, h: f64, layer: &str, entities: &mut Vec<DxfEntity>) {
    let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    for i in 0..4 {
        entities.push(DxfEntity::Line {
            layer: layer.to_owned(),
            start: corners[i],
            end: corners[(i + 1) % 4],
        });
    }
}

fn emit_dxf_gdt_symbol(
    characteristic: GdtCharacteristic,
    cx: f64,
    cy: f64,
    cell: f64,
    entities: &mut Vec<DxfEntity>,
) {
    let r = cell * 0.28;
    fn push_line(entities: &mut Vec<DxfEntity>, start: [f64; 2], end: [f64; 2]) {
        entities.push(DxfEntity::Line {
            layer: LAYER_GDT.to_owned(),
            start,
            end,
        });
    }
    match characteristic {
        GdtCharacteristic::Flatness => {
            let slant = r * 0.45;
            push_line(
                entities,
                [cx - r - slant * 0.5, cy - r * 0.6],
                [cx + r - slant * 0.5, cy - r * 0.6],
            );
            push_line(
                entities,
                [cx + r - slant * 0.5, cy - r * 0.6],
                [cx + r + slant * 0.5, cy + r * 0.6],
            );
            push_line(
                entities,
                [cx + r + slant * 0.5, cy + r * 0.6],
                [cx - r + slant * 0.5, cy + r * 0.6],
            );
            push_line(
                entities,
                [cx - r + slant * 0.5, cy + r * 0.6],
                [cx - r - slant * 0.5, cy - r * 0.6],
            );
        }
        GdtCharacteristic::Perpendicularity => {
            push_line(entities, [cx - r, cy - r * 0.8], [cx + r, cy - r * 0.8]);
            push_line(entities, [cx, cy - r * 0.8], [cx, cy + r * 0.9]);
        }
        GdtCharacteristic::Concentricity => {
            entities.push(DxfEntity::Circle {
                layer: LAYER_GDT.to_owned(),
                center: [cx, cy],
                radius: r,
            });
            entities.push(DxfEntity::Circle {
                layer: LAYER_GDT.to_owned(),
                center: [cx, cy],
                radius: r * 0.5,
            });
        }
        GdtCharacteristic::Position => {
            entities.push(DxfEntity::Circle {
                layer: LAYER_GDT.to_owned(),
                center: [cx, cy],
                radius: r * 0.72,
            });
            push_line(entities, [cx - r, cy], [cx + r, cy]);
            push_line(entities, [cx, cy - r], [cx, cy + r]);
        }
        GdtCharacteristic::Parallelism => {
            push_line(
                entities,
                [cx - r * 0.65, cy - r * 0.8],
                [cx - r * 0.15, cy + r * 0.8],
            );
            push_line(
                entities,
                [cx + r * 0.15, cy - r * 0.8],
                [cx + r * 0.65, cy + r * 0.8],
            );
        }
    }
}

fn emit_dxf_fcf(
    fcf: &FeatureControlFrame,
    offset: [f64; 2],
    text_h: f64,
    entities: &mut Vec<DxfEntity>,
) {
    let anchor = [fcf.anchor[0] + offset[0], fcf.anchor[1] + offset[1]];
    let bx = fcf.frame_pos[0] + offset[0];
    let by = fcf.frame_pos[1] + offset[1];
    let box_h = text_h * 1.9;
    let sym_w = box_h;
    let zone_text = fcf.zone_label_ascii();
    let zone_w = (zone_text.len() as f64 * text_h * 0.72).max(box_h * 1.6);
    let datum_w = box_h;
    let total_w = sym_w + zone_w + (fcf.datums.len() as f64) * datum_w;

    // Leader from frame edge to feature anchor
    let leader_start = if anchor[0] < bx {
        [bx, by + box_h * 0.5]
    } else {
        [bx + total_w, by + box_h * 0.5]
    };
    entities.push(DxfEntity::Line {
        layer: LAYER_GDT.to_owned(),
        start: leader_start,
        end: anchor,
    });

    emit_dxf_box(bx, by, total_w, box_h, LAYER_GDT, entities);
    emit_dxf_gdt_symbol(
        fcf.characteristic,
        bx + sym_w * 0.5,
        by + box_h * 0.5,
        box_h,
        entities,
    );

    let mut cur_x = bx + sym_w;
    entities.push(DxfEntity::Line {
        layer: LAYER_GDT.to_owned(),
        start: [cur_x, by],
        end: [cur_x, by + box_h],
    });
    entities.push(DxfEntity::Text {
        layer: LAYER_GDT.to_owned(),
        position: [cur_x + text_h * 0.25, by + (box_h - text_h) * 0.5],
        height: text_h,
        text: zone_text,
    });
    cur_x += zone_w;

    for datum in &fcf.datums {
        entities.push(DxfEntity::Line {
            layer: LAYER_GDT.to_owned(),
            start: [cur_x, by],
            end: [cur_x, by + box_h],
        });
        entities.push(DxfEntity::Text {
            layer: LAYER_GDT.to_owned(),
            position: [cur_x + datum_w * 0.32, by + (box_h - text_h) * 0.5],
            height: text_h,
            text: dxf_ascii_sanitize(datum),
        });
        cur_x += datum_w;
    }
}

fn emit_dxf_datum(
    datum: &DatumSymbol,
    offset: [f64; 2],
    text_h: f64,
    entities: &mut Vec<DxfEntity>,
) {
    let anchor = [datum.anchor[0] + offset[0], datum.anchor[1] + offset[1]];
    let cx = datum.tag_pos[0] + offset[0];
    let cy = datum.tag_pos[1] + offset[1];
    let box_s = text_h * 1.8;
    entities.push(DxfEntity::Line {
        layer: LAYER_GDT.to_owned(),
        start: anchor,
        end: [cx, cy],
    });
    emit_dxf_box(
        cx - box_s * 0.5,
        cy - box_s * 0.5,
        box_s,
        box_s,
        LAYER_GDT,
        entities,
    );
    entities.push(DxfEntity::Text {
        layer: LAYER_GDT.to_owned(),
        position: [cx - text_h * 0.3, cy - text_h * 0.45],
        height: text_h,
        text: dxf_ascii_sanitize(&datum.label),
    });
}

/// Read a DXF file from `path`.
pub fn read_dxf(path: &Path) -> Result<DxfDrawing, DxfError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| DxfError::Io(format!("{}: {error}", path.display())))?;
    read_dxf_str(&text)
}

/// Read a DXF file from `path` and extract validated closed 2D `Profile`s in `target_unit`.
pub fn read_dxf_profiles(path: &Path, target_unit: Unit) -> Result<Vec<Profile>, DxfError> {
    let drawing = read_dxf(path)?;
    dxf_to_profiles(&drawing, target_unit)
}

/// Read a DXF file from `path`, returning validated `Profile`s in `target_unit` alongside
/// any `$INSUNITS` source unit declared by the file.
pub fn read_dxf_profiles_with_unit(
    path: &Path,
    target_unit: Unit,
) -> Result<(Vec<Profile>, Option<Unit>), DxfError> {
    let drawing = read_dxf(path)?;
    let unit = drawing.unit;
    let profiles = dxf_to_profiles(&drawing, target_unit)?;
    Ok((profiles, unit))
}

/// Convert a parsed `DxfDrawing` into validated closed 2D `Profile`s scaled into `target_unit`.
///
/// Honors `$INSUNITS` when present (falling back to `target_unit` when absent or unitless),
/// chains open `LINE`/`ARC` segments by endpoint proximity, expands `LWPOLYLINE`/`POLYLINE`
/// bulges into circular arcs, orients outer contours CCW and nested holes CW, and refuses
/// open, degenerate, or self-crossing geometry explicitly.
pub fn dxf_to_profiles(drawing: &DxfDrawing, target_unit: Unit) -> Result<Vec<Profile>, DxfError> {
    let source_unit = drawing.unit.unwrap_or(target_unit);
    let scale = mm_per(source_unit) / mm_per(target_unit);
    let mut collector = ContourCollector::default();

    for entity in &drawing.entities {
        match entity {
            DxfEntity::Line { start, end, .. } => {
                let seg = Segment::Line {
                    from: Point2::new(start[0] * scale, start[1] * scale),
                    to: Point2::new(end[0] * scale, end[1] * scale),
                };
                collector
                    .push_open_segment(seg)
                    .map_err(DxfError::InvalidProfile)?;
            }
            DxfEntity::Circle { center, radius, .. } => {
                collector
                    .push_circle(
                        Point2::new(center[0] * scale, center[1] * scale),
                        *radius * scale,
                    )
                    .map_err(DxfError::InvalidProfile)?;
            }
            DxfEntity::Arc {
                center,
                radius,
                start_angle_deg,
                end_angle_deg,
                ..
            } => {
                if !radius.is_finite() || *radius <= 0.0 {
                    return Err(DxfError::InvalidProfile(format!(
                        "ARC radius must be positive, got {radius}"
                    )));
                }
                let r = *radius * scale;
                let c = Point2::new(center[0] * scale, center[1] * scale);
                let sweep_deg = (end_angle_deg - start_angle_deg).rem_euclid(360.0);
                if sweep_deg <= 1e-9 || (sweep_deg - 360.0).abs() <= 1e-9 {
                    collector
                        .push_circle(c, r)
                        .map_err(DxfError::InvalidProfile)?;
                } else {
                    let a0 = start_angle_deg.to_radians();
                    let a1 = end_angle_deg.to_radians();
                    let from = Point2::new(c.x + r * a0.cos(), c.y + r * a0.sin());
                    let to = Point2::new(c.x + r * a1.cos(), c.y + r * a1.sin());
                    collector
                        .push_open_segment(Segment::Arc {
                            centre: c,
                            radius: r,
                            from,
                            to,
                            turn: Turn::Ccw,
                        })
                        .map_err(DxfError::InvalidProfile)?;
                }
            }
            DxfEntity::LwPolyline {
                closed, vertices, ..
            }
            | DxfEntity::Polyline {
                closed, vertices, ..
            } => {
                push_dxf_polyline(&mut collector, *closed, vertices, scale)?;
            }
            DxfEntity::Text { .. } => {}
        }
    }

    collector.build_profiles().map_err(DxfError::InvalidProfile)
}

fn push_dxf_polyline(
    collector: &mut ContourCollector,
    closed_flag: bool,
    vertices: &[DxfPolylineVertex],
    scale: f64,
) -> Result<(), DxfError> {
    if vertices.len() < 2 {
        return Err(DxfError::InvalidProfile(
            "polyline has fewer than two vertices".to_owned(),
        ));
    }
    let scaled_pts: Vec<Point2> = vertices
        .iter()
        .map(|v| Point2::new(v.x * scale, v.y * scale))
        .collect();
    let max_coord = scaled_pts
        .iter()
        .flat_map(|p| [p.x.abs(), p.y.abs()])
        .fold(0.0f64, f64::max);
    let tol = 1e-6 * (1.0 + max_coord);

    let endpoints_match = scaled_pts
        .first()
        .zip(scaled_pts.last())
        .is_some_and(|(a, b)| a.distance(*b) <= tol);
    let is_closed = closed_flag || endpoints_match;

    let mut segs = Vec::new();
    for i in 0..vertices.len() - 1 {
        let mut piece = segments_from_bulge(scaled_pts[i], scaled_pts[i + 1], vertices[i].bulge)
            .map_err(DxfError::InvalidProfile)?;
        segs.append(&mut piece);
    }
    if is_closed {
        let mut closing = segments_from_bulge(
            *scaled_pts.last().expect("non-empty"),
            scaled_pts[0],
            vertices.last().expect("non-empty").bulge,
        )
        .map_err(DxfError::InvalidProfile)?;
        segs.append(&mut closing);
        if segs.len() < 2 {
            return Err(DxfError::InvalidProfile(
                "closed polyline degenerates to fewer than two segments".to_owned(),
            ));
        }
        collector
            .push_closed_loop(segs)
            .map_err(DxfError::InvalidProfile)?;
    } else {
        if segs.is_empty() {
            return Err(DxfError::InvalidProfile(
                "open polyline has zero-length span".to_owned(),
            ));
        }
        for seg in segs {
            collector
                .push_open_segment(seg)
                .map_err(DxfError::InvalidProfile)?;
        }
    }
    Ok(())
}

pub(crate) fn mm_per(unit: Unit) -> f64 {
    match unit {
        Unit::Millimetre => 1.0,
        Unit::Centimetre => 10.0,
        Unit::Metre => 1000.0,
        Unit::Inch => 25.4,
    }
}

/// Parse an ASCII DXF R12 string into `DxfDrawing`.
pub fn read_dxf_str(text: &str) -> Result<DxfDrawing, DxfError> {
    let pairs = parse_pairs(text)?;
    let mut acad_version = String::new();
    let mut unit: Option<Unit> = None;
    let mut linetypes = Vec::new();
    let mut layers = Vec::new();
    let mut entities = Vec::new();

    let mut idx = 0usize;
    let mut saw_entities = false;
    while idx < pairs.len() {
        let (code, val, line) = &pairs[idx];
        if *code == 0 && val == "EOF" {
            break;
        }
        if *code == 0 && val == "SECTION" {
            idx += 1;
            let Some((sec_code, sec_name, sec_line)) = pairs.get(idx) else {
                return Err(DxfError::Malformed {
                    line: *line,
                    what: "SECTION missing name".to_owned(),
                });
            };
            if *sec_code != 2 {
                return Err(DxfError::Malformed {
                    line: *sec_line,
                    what: format!("expected section name group 2, got {sec_code}"),
                });
            }
            idx += 1;
            match sec_name.as_str() {
                "HEADER" => {
                    idx = parse_header_section(&pairs, idx, &mut acad_version, &mut unit)?;
                }
                "TABLES" => {
                    idx = parse_tables_section(&pairs, idx, &mut linetypes, &mut layers)?;
                }
                "ENTITIES" => {
                    saw_entities = true;
                    idx = parse_entities_section(&pairs, idx, &mut entities)?;
                }
                _ => {
                    idx = skip_to_endsec(&pairs, idx, *sec_line)?;
                }
            }
            continue;
        }
        return Err(DxfError::Malformed {
            line: *line,
            what: format!("unexpected top-level DXF record ({code}, `{val}`)"),
        });
    }

    if !saw_entities {
        return Err(DxfError::Malformed {
            line: 1,
            what: "missing ENTITIES section".to_owned(),
        });
    }

    Ok(DxfDrawing {
        acad_version,
        unit,
        linetypes,
        layers,
        entities,
    })
}

fn view_offset(
    proj: &DrawingProjection,
    cell_x: f64,
    cell_y: f64,
    cell_w: f64,
    cell_h: f64,
) -> [f64; 2] {
    if proj.is_empty() {
        return [cell_x, cell_y];
    }
    let size = proj.bounds_size();
    let pad_x = (cell_w - size[0]) * 0.5;
    let pad_y = (cell_h - size[1]) * 0.5;
    [
        cell_x + pad_x - proj.bounds_min[0],
        cell_y + pad_y - proj.bounds_min[1],
    ]
}

fn layer_for_kind(kind: ProjectedEdgeKind) -> &'static str {
    match kind {
        ProjectedEdgeKind::Visible => LAYER_VISIBLE,
        ProjectedEdgeKind::Hidden => LAYER_HIDDEN,
        ProjectedEdgeKind::Silhouette => LAYER_SILHOUETTE,
        ProjectedEdgeKind::Centerline => LAYER_CENTER,
        ProjectedEdgeKind::Hatch => LAYER_HATCH,
    }
}

fn curve_to_dxf_entity(curve: ProjectedCurve2D, layer: &str, offset: [f64; 2]) -> DxfEntity {
    match curve {
        ProjectedCurve2D::Line { start, end } => DxfEntity::Line {
            layer: layer.to_owned(),
            start: [start[0] + offset[0], start[1] + offset[1]],
            end: [end[0] + offset[0], end[1] + offset[1]],
        },
        ProjectedCurve2D::Circle { center, radius } => DxfEntity::Circle {
            layer: layer.to_owned(),
            center: [center[0] + offset[0], center[1] + offset[1]],
            radius,
        },
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => {
            // DXF ARC always sweeps CCW from start_angle_deg to end_angle_deg.
            let (s_rad, e_rad) = if ccw {
                (start_angle, end_angle)
            } else {
                (end_angle, start_angle)
            };
            DxfEntity::Arc {
                layer: layer.to_owned(),
                center: [center[0] + offset[0], center[1] + offset[1]],
                radius,
                start_angle_deg: normalize_deg(s_rad.to_degrees()),
                end_angle_deg: normalize_deg(e_rad.to_degrees()),
            }
        }
    }
}

fn profile_segment_to_dxf(seg: Segment, layer: &str) -> DxfEntity {
    match seg {
        Segment::Line { from, to } => DxfEntity::Line {
            layer: layer.to_owned(),
            start: [from.x, from.y],
            end: [to.x, to.y],
        },
        Segment::Arc {
            centre,
            radius,
            from,
            to,
            turn,
        } => {
            if is_full_circle(from, to, radius) {
                DxfEntity::Circle {
                    layer: layer.to_owned(),
                    center: [centre.x, centre.y],
                    radius,
                }
            } else {
                let a_from = (from.y - centre.y).atan2(from.x - centre.x);
                let a_to = (to.y - centre.y).atan2(to.x - centre.x);
                let (s_rad, e_rad) = match turn {
                    Turn::Ccw => (a_from, a_to),
                    Turn::Cw => (a_to, a_from),
                };
                DxfEntity::Arc {
                    layer: layer.to_owned(),
                    center: [centre.x, centre.y],
                    radius,
                    start_angle_deg: normalize_deg(s_rad.to_degrees()),
                    end_angle_deg: normalize_deg(e_rad.to_degrees()),
                }
            }
        }
    }
}

pub(crate) fn is_full_circle(from: Point2, to: Point2, radius: f64) -> bool {
    from.distance(to) <= 1e-9 * (1.0 + radius.abs())
}

fn normalize_deg(deg: f64) -> f64 {
    let mut r = deg.rem_euclid(360.0);
    if (r - 360.0).abs() <= 1e-12 || r.abs() <= 1e-12 {
        r = 0.0;
    }
    r
}

fn insunits_code(unit: Unit) -> i32 {
    match unit {
        Unit::Inch => 1,
        Unit::Millimetre => 4,
        Unit::Centimetre => 5,
        Unit::Metre => 6,
    }
}

fn unit_from_insunits(code: i32, line: usize) -> Result<Option<Unit>, DxfError> {
    match code {
        0 => Ok(None),
        1 => Ok(Some(Unit::Inch)),
        4 => Ok(Some(Unit::Millimetre)),
        5 => Ok(Some(Unit::Centimetre)),
        6 => Ok(Some(Unit::Metre)),
        other => Err(DxfError::Malformed {
            line,
            what: format!("unsupported DXF $INSUNITS code {other}"),
        }),
    }
}

fn fmt_num(v: f64) -> String {
    let clean = if v.abs() < 1e-12 { 0.0 } else { v };
    format!("{clean}")
}

fn render_dxf(unit: Unit, entities: &[DxfEntity]) -> String {
    let mut out = String::with_capacity(1024 + entities.len() * 96);
    let mut pair = |code: i32, value: &str| {
        out.push_str(&format!("{code}\n{value}\n"));
    };

    // HEADER
    pair(0, "SECTION");
    pair(2, "HEADER");
    pair(9, "$ACADVER");
    pair(1, "AC1009");
    pair(9, "$INSUNITS");
    pair(70, &insunits_code(unit).to_string());
    pair(0, "ENDSEC");

    // TABLES
    pair(0, "SECTION");
    pair(2, "TABLES");

    // LTYPE table
    pair(0, "TABLE");
    pair(2, "LTYPE");
    pair(70, "3");
    // CONTINUOUS
    pair(0, "LTYPE");
    pair(2, "CONTINUOUS");
    pair(70, "0");
    pair(3, "Solid line");
    pair(72, "65");
    pair(73, "0");
    pair(40, "0.0");
    // DASHED
    pair(0, "LTYPE");
    pair(2, "DASHED");
    pair(70, "0");
    pair(3, "Dashed __ __ __");
    pair(72, "65");
    pair(73, "2");
    pair(40, "5.0");
    pair(49, "3.0");
    pair(49, "-2.0");
    // CENTER
    pair(0, "LTYPE");
    pair(2, "CENTER");
    pair(70, "0");
    pair(3, "Center ____ _ ____ _");
    pair(72, "65");
    pair(73, "4");
    pair(40, "14.0");
    pair(49, "8.0");
    pair(49, "-2.0");
    pair(49, "2.0");
    pair(49, "-2.0");
    pair(0, "ENDTAB");

    // LAYER table: the six core layers always, and every annotation or sheet layer this
    // file draws on — a layer an entity names must exist, or a reader invents its properties.
    let used = |name: &str| entities.iter().any(|entity| entity.layer() == name);
    let mut layer_records: Vec<(&str, &str, &str)> = vec![
        (LAYER_VISIBLE, "7", "CONTINUOUS"),
        (LAYER_HIDDEN, "8", "DASHED"),
        (LAYER_SILHOUETTE, "7", "CONTINUOUS"),
        (LAYER_PROFILE, "3", "CONTINUOUS"),
        (LAYER_CENTER, "1", "CENTER"),
        (LAYER_HATCH, "8", "CONTINUOUS"),
    ];
    for (name, color, ltype) in [
        (LAYER_DIMENSIONS, "5", "CONTINUOUS"),
        (LAYER_GDT, "5", "CONTINUOUS"),
        (LAYER_CALLOUT, "5", "DASHED"),
        (LAYER_SHEET, "7", "CONTINUOUS"),
    ] {
        if used(name) {
            layer_records.push((name, color, ltype));
        }
    }
    pair(0, "TABLE");
    pair(2, "LAYER");
    pair(70, &layer_records.len().to_string());
    for (name, color, ltype) in layer_records {
        pair(0, "LAYER");
        pair(2, name);
        pair(70, "0");
        pair(62, color);
        pair(6, ltype);
    }
    pair(0, "ENDTAB");
    pair(0, "ENDSEC");

    // ENTITIES
    pair(0, "SECTION");
    pair(2, "ENTITIES");
    for entity in entities {
        match entity {
            DxfEntity::Line { layer, start, end } => {
                pair(0, "LINE");
                pair(8, layer);
                pair(10, &fmt_num(start[0]));
                pair(20, &fmt_num(start[1]));
                pair(30, "0.0");
                pair(11, &fmt_num(end[0]));
                pair(21, &fmt_num(end[1]));
                pair(31, "0.0");
            }
            DxfEntity::Arc {
                layer,
                center,
                radius,
                start_angle_deg,
                end_angle_deg,
            } => {
                pair(0, "ARC");
                pair(8, layer);
                pair(10, &fmt_num(center[0]));
                pair(20, &fmt_num(center[1]));
                pair(30, "0.0");
                pair(40, &fmt_num(*radius));
                pair(50, &fmt_num(*start_angle_deg));
                pair(51, &fmt_num(*end_angle_deg));
            }
            DxfEntity::Circle {
                layer,
                center,
                radius,
            } => {
                pair(0, "CIRCLE");
                pair(8, layer);
                pair(10, &fmt_num(center[0]));
                pair(20, &fmt_num(center[1]));
                pair(30, "0.0");
                pair(40, &fmt_num(*radius));
            }
            DxfEntity::LwPolyline {
                layer,
                closed,
                vertices,
            } => {
                pair(0, "LWPOLYLINE");
                pair(8, layer);
                pair(90, &vertices.len().to_string());
                pair(70, if *closed { "1" } else { "0" });
                for v in vertices {
                    pair(10, &fmt_num(v.x));
                    pair(20, &fmt_num(v.y));
                    if v.bulge.abs() > 1e-12 {
                        pair(42, &fmt_num(v.bulge));
                    }
                }
            }
            DxfEntity::Polyline {
                layer,
                closed,
                vertices,
            } => {
                pair(0, "POLYLINE");
                pair(8, layer);
                pair(66, "1");
                pair(70, if *closed { "1" } else { "0" });
                for v in vertices {
                    pair(0, "VERTEX");
                    pair(8, layer);
                    pair(10, &fmt_num(v.x));
                    pair(20, &fmt_num(v.y));
                    pair(30, "0.0");
                    if v.bulge.abs() > 1e-12 {
                        pair(42, &fmt_num(v.bulge));
                    }
                }
                pair(0, "SEQEND");
                pair(8, layer);
            }
            DxfEntity::Text {
                layer,
                position,
                height,
                text,
            } => {
                pair(0, "TEXT");
                pair(8, layer);
                pair(10, &fmt_num(position[0]));
                pair(20, &fmt_num(position[1]));
                pair(30, "0.0");
                pair(40, &fmt_num(*height));
                pair(1, &dxf_ascii_sanitize(text));
            }
        }
    }
    pair(0, "ENDSEC");
    pair(0, "EOF");
    out
}

// ---------------------------------------------------------------------------
// DXF R12 parser
// ---------------------------------------------------------------------------

fn parse_pairs(text: &str) -> Result<Vec<(i32, String, usize)>, DxfError> {
    let lines: Vec<&str> = text.lines().collect();
    if !lines.len().is_multiple_of(2) {
        return Err(DxfError::Malformed {
            line: lines.len(),
            what: "DXF has an odd number of lines (unpaired group code)".to_owned(),
        });
    }
    let mut pairs = Vec::with_capacity(lines.len() / 2);
    for (pair_idx, chunk) in lines.as_chunks::<2>().0.iter().enumerate() {
        let code_line = pair_idx * 2 + 1;
        let code: i32 = chunk[0].trim().parse().map_err(|_| DxfError::Malformed {
            line: code_line,
            what: format!("invalid DXF group code `{}`", chunk[0].trim()),
        })?;
        pairs.push((
            code,
            chunk[1].trim_end_matches('\r').trim().to_owned(),
            code_line,
        ));
    }
    Ok(pairs)
}

fn parse_header_section(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    acad_version: &mut String,
    unit: &mut Option<Unit>,
) -> Result<usize, DxfError> {
    let mut current_var: Option<String> = None;
    while idx < pairs.len() {
        let (code, val, line) = &pairs[idx];
        idx += 1;
        if *code == 0 && val == "ENDSEC" {
            return Ok(idx);
        }
        if *code == 9 {
            current_var = Some(val.clone());
            continue;
        }
        if let Some(var) = current_var.as_deref() {
            match (var, *code) {
                ("$ACADVER", 1) => {
                    *acad_version = val.clone();
                }
                ("$INSUNITS", 70) => {
                    let num: i32 = val.parse().map_err(|_| DxfError::Malformed {
                        line: *line,
                        what: format!("invalid $INSUNITS integer `{val}`"),
                    })?;
                    *unit = unit_from_insunits(num, *line)?;
                }
                _ => {}
            }
        }
    }
    Err(DxfError::Malformed {
        line: pairs.last().map_or(1, |p| p.2),
        what: "unterminated HEADER section".to_owned(),
    })
}

fn parse_tables_section(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    linetypes: &mut Vec<String>,
    layers: &mut Vec<DxfLayer>,
) -> Result<usize, DxfError> {
    let mut current_table: Option<String> = None;
    let mut record_kind: Option<String> = None;
    let mut name = String::new();
    let mut ltype = String::from("CONTINUOUS");
    let mut color = 7i32;

    let flush_record = |kind: Option<String>,
                        name: &mut String,
                        ltype: &mut String,
                        color: &mut i32,
                        linetypes: &mut Vec<String>,
                        layers: &mut Vec<DxfLayer>| {
        if let Some(k) = kind {
            match k.as_str() {
                "LTYPE" if !name.is_empty() => linetypes.push(name.clone()),
                "LAYER" if !name.is_empty() => layers.push(DxfLayer {
                    name: name.clone(),
                    linetype: ltype.clone(),
                    color: *color,
                }),
                _ => {}
            }
        }
        name.clear();
        *ltype = String::from("CONTINUOUS");
        *color = 7;
    };

    while idx < pairs.len() {
        let (code, val, line) = &pairs[idx];
        idx += 1;
        if *code == 0 {
            flush_record(
                record_kind.take(),
                &mut name,
                &mut ltype,
                &mut color,
                linetypes,
                layers,
            );
            match val.as_str() {
                "ENDSEC" => return Ok(idx),
                "TABLE" => {
                    let Some((nc, nv, nl)) = pairs.get(idx) else {
                        return Err(DxfError::Malformed {
                            line: *line,
                            what: "TABLE missing name".to_owned(),
                        });
                    };
                    if *nc != 2 {
                        return Err(DxfError::Malformed {
                            line: *nl,
                            what: format!("expected table name group 2, got {nc}"),
                        });
                    }
                    current_table = Some(nv.clone());
                    idx += 1;
                }
                "ENDTAB" => {
                    current_table = None;
                }
                other if current_table.as_deref() == Some(other) => {
                    record_kind = Some(other.to_owned());
                }
                _ => {}
            }
            continue;
        }
        if record_kind.is_some() {
            match *code {
                2 => name = val.clone(),
                6 => ltype = val.clone(),
                62 => {
                    color = val.parse().map_err(|_| DxfError::Malformed {
                        line: *line,
                        what: format!("invalid layer color `{val}`"),
                    })?;
                }
                _ => {}
            }
        }
    }
    Err(DxfError::Malformed {
        line: pairs.last().map_or(1, |p| p.2),
        what: "unterminated TABLES section".to_owned(),
    })
}

fn parse_entities_section(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    entities: &mut Vec<DxfEntity>,
) -> Result<usize, DxfError> {
    while idx < pairs.len() {
        let (code, val, line) = &pairs[idx];
        idx += 1;
        if *code != 0 {
            return Err(DxfError::Malformed {
                line: *line,
                what: format!("expected entity start group 0, got {code}"),
            });
        }
        if val == "ENDSEC" {
            return Ok(idx);
        }
        let kind = val.as_str();
        let entity_line = *line;
        if kind == "LWPOLYLINE" {
            let (entity, next_idx) = parse_lwpolyline(pairs, idx, entity_line)?;
            idx = next_idx;
            entities.push(entity);
            continue;
        }
        if kind == "POLYLINE" {
            let (entity, next_idx) = parse_polyline(pairs, idx, entity_line)?;
            idx = next_idx;
            entities.push(entity);
            continue;
        }

        let mut layer = String::from("0");
        let mut x1 = 0.0f64;
        let mut y1 = 0.0f64;
        let mut x2 = 0.0f64;
        let mut y2 = 0.0f64;
        let mut radius = None;
        let mut start_angle = None;
        let mut end_angle = None;
        let mut text_val = None;

        while idx < pairs.len() && pairs[idx].0 != 0 {
            let (ec, ev, el) = &pairs[idx];
            idx += 1;
            let parse_f64 = |s: &str| parse_dxf_f64(s, *el);
            match *ec {
                1 => text_val = Some(ev.clone()),
                8 => layer = ev.clone(),
                10 => x1 = parse_f64(ev)?,
                20 => y1 = parse_f64(ev)?,
                11 => x2 = parse_f64(ev)?,
                21 => y2 = parse_f64(ev)?,
                40 => radius = Some(parse_f64(ev)?),
                50 => start_angle = Some(parse_f64(ev)?),
                51 => end_angle = Some(parse_f64(ev)?),
                _ => {}
            }
        }

        match kind {
            "LINE" => {
                entities.push(DxfEntity::Line {
                    layer,
                    start: [x1, y1],
                    end: [x2, y2],
                });
            }
            "CIRCLE" => {
                let r = radius.ok_or_else(|| DxfError::Malformed {
                    line: entity_line,
                    what: "CIRCLE missing radius (group 40)".to_owned(),
                })?;
                if r <= 0.0 {
                    return Err(DxfError::Malformed {
                        line: entity_line,
                        what: format!("CIRCLE radius must be positive, got {r}"),
                    });
                }
                entities.push(DxfEntity::Circle {
                    layer,
                    center: [x1, y1],
                    radius: r,
                });
            }
            "ARC" => {
                let r = radius.ok_or_else(|| DxfError::Malformed {
                    line: entity_line,
                    what: "ARC missing radius (group 40)".to_owned(),
                })?;
                if r <= 0.0 {
                    return Err(DxfError::Malformed {
                        line: entity_line,
                        what: format!("ARC radius must be positive, got {r}"),
                    });
                }
                let s = start_angle.ok_or_else(|| DxfError::Malformed {
                    line: entity_line,
                    what: "ARC missing start angle (group 50)".to_owned(),
                })?;
                let e = end_angle.ok_or_else(|| DxfError::Malformed {
                    line: entity_line,
                    what: "ARC missing end angle (group 51)".to_owned(),
                })?;
                entities.push(DxfEntity::Arc {
                    layer,
                    center: [x1, y1],
                    radius: r,
                    start_angle_deg: s,
                    end_angle_deg: e,
                });
            }
            "TEXT" => {
                let h = radius.unwrap_or(2.5);
                if h <= 0.0 {
                    return Err(DxfError::Malformed {
                        line: entity_line,
                        what: format!("TEXT height must be positive, got {h}"),
                    });
                }
                entities.push(DxfEntity::Text {
                    layer,
                    position: [x1, y1],
                    height: h,
                    text: text_val.unwrap_or_default(),
                });
            }
            other => {
                return Err(DxfError::UnsupportedEntity {
                    entity: other.to_owned(),
                    line: entity_line,
                });
            }
        }
    }
    Err(DxfError::Malformed {
        line: pairs.last().map_or(1, |p| p.2),
        what: "unterminated ENTITIES section".to_owned(),
    })
}

fn skip_to_endsec(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    start_line: usize,
) -> Result<usize, DxfError> {
    while idx < pairs.len() {
        let (code, val, _) = &pairs[idx];
        idx += 1;
        if *code == 0 && val == "ENDSEC" {
            return Ok(idx);
        }
    }
    Err(DxfError::Malformed {
        line: start_line,
        what: "unterminated SECTION".to_owned(),
    })
}

fn parse_dxf_f64(s: &str, line: usize) -> Result<f64, DxfError> {
    let v: f64 = s.parse().map_err(|_| DxfError::Malformed {
        line,
        what: format!("invalid DXF coordinate `{s}`"),
    })?;
    if !v.is_finite() {
        return Err(DxfError::Malformed {
            line,
            what: "non-finite DXF coordinate".to_owned(),
        });
    }
    Ok(v)
}

fn parse_dxf_i32(s: &str, line: usize) -> Result<i32, DxfError> {
    s.parse().map_err(|_| DxfError::Malformed {
        line,
        what: format!("invalid DXF integer `{s}`"),
    })
}

fn parse_lwpolyline(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    entity_line: usize,
) -> Result<(DxfEntity, usize), DxfError> {
    let mut layer = String::from("0");
    let mut flags = 0i32;
    let mut vertices = Vec::new();
    let mut current: Option<(f64, Option<f64>, f64)> = None;

    while idx < pairs.len() && pairs[idx].0 != 0 {
        let (ec, ev, el) = &pairs[idx];
        idx += 1;
        match *ec {
            8 => layer = ev.clone(),
            70 => flags = parse_dxf_i32(ev, *el)?,
            10 => {
                if let Some((x, y_opt, bulge)) = current.take() {
                    let y = y_opt.ok_or_else(|| DxfError::Malformed {
                        line: entity_line,
                        what: "LWPOLYLINE vertex missing Y coordinate (group 20)".to_owned(),
                    })?;
                    vertices.push(DxfPolylineVertex { x, y, bulge });
                }
                current = Some((parse_dxf_f64(ev, *el)?, None, 0.0));
            }
            20 => {
                let y = parse_dxf_f64(ev, *el)?;
                let Some((_, y_opt, _)) = current.as_mut() else {
                    return Err(DxfError::Malformed {
                        line: *el,
                        what: "LWPOLYLINE Y coordinate (group 20) without X (group 10)".to_owned(),
                    });
                };
                *y_opt = Some(y);
            }
            42 => {
                let bulge = parse_dxf_f64(ev, *el)?;
                if let Some((_, _, b)) = current.as_mut() {
                    *b = bulge;
                }
            }
            _ => {}
        }
    }

    if let Some((x, y_opt, bulge)) = current.take() {
        let y = y_opt.ok_or_else(|| DxfError::Malformed {
            line: entity_line,
            what: "LWPOLYLINE vertex missing Y coordinate (group 20)".to_owned(),
        })?;
        vertices.push(DxfPolylineVertex { x, y, bulge });
    }

    if vertices.is_empty() {
        return Err(DxfError::Malformed {
            line: entity_line,
            what: "LWPOLYLINE has no vertices".to_owned(),
        });
    }

    Ok((
        DxfEntity::LwPolyline {
            layer,
            closed: (flags & 1) != 0,
            vertices,
        },
        idx,
    ))
}

fn parse_polyline(
    pairs: &[(i32, String, usize)],
    mut idx: usize,
    entity_line: usize,
) -> Result<(DxfEntity, usize), DxfError> {
    let mut layer = String::from("0");
    let mut flags = 0i32;

    while idx < pairs.len() && pairs[idx].0 != 0 {
        let (ec, ev, el) = &pairs[idx];
        idx += 1;
        match *ec {
            8 => layer = ev.clone(),
            70 => flags = parse_dxf_i32(ev, *el)?,
            _ => {}
        }
    }

    if (flags & (16 | 64)) != 0 {
        return Err(DxfError::UnsupportedEntity {
            entity: "POLYLINE_MESH".to_owned(),
            line: entity_line,
        });
    }

    let mut vertices = Vec::new();
    let mut saw_seqend = false;
    while idx < pairs.len() {
        let (code, val, line) = &pairs[idx];
        if *code != 0 {
            return Err(DxfError::Malformed {
                line: *line,
                what: format!("expected VERTEX or SEQEND group 0, got {code}"),
            });
        }
        if val == "SEQEND" {
            idx += 1;
            while idx < pairs.len() && pairs[idx].0 != 0 {
                idx += 1;
            }
            saw_seqend = true;
            break;
        }
        if val != "VERTEX" {
            return Err(DxfError::Malformed {
                line: *line,
                what: format!("expected VERTEX or SEQEND inside POLYLINE, got `{val}`"),
            });
        }
        idx += 1;
        let mut x = None;
        let mut y = None;
        let mut bulge = 0.0;
        while idx < pairs.len() && pairs[idx].0 != 0 {
            let (vc, vv, vl) = &pairs[idx];
            idx += 1;
            match *vc {
                10 => x = Some(parse_dxf_f64(vv, *vl)?),
                20 => y = Some(parse_dxf_f64(vv, *vl)?),
                42 => bulge = parse_dxf_f64(vv, *vl)?,
                _ => {}
            }
        }
        let vx = x.ok_or_else(|| DxfError::Malformed {
            line: *line,
            what: "VERTEX missing X coordinate (group 10)".to_owned(),
        })?;
        let vy = y.ok_or_else(|| DxfError::Malformed {
            line: *line,
            what: "VERTEX missing Y coordinate (group 20)".to_owned(),
        })?;
        vertices.push(DxfPolylineVertex {
            x: vx,
            y: vy,
            bulge,
        });
    }

    if !saw_seqend {
        return Err(DxfError::Malformed {
            line: entity_line,
            what: "unterminated POLYLINE missing SEQEND".to_owned(),
        });
    }
    if vertices.is_empty() {
        return Err(DxfError::Malformed {
            line: entity_line,
            what: "POLYLINE has no VERTEX records".to_owned(),
        });
    }

    Ok((
        DxfEntity::Polyline {
            layer,
            closed: (flags & 1) != 0,
            vertices,
        },
        idx,
    ))
}
