//! Pure-Rust zero-dependency DXF R12 (`AC1009`) writer and reader.
//!
//! Emits and parses ASCII DXF `AC1009` with `$INSUNITS`, `LTYPE` (`CONTINUOUS`,
//! `DASHED`, `CENTER`), `LAYER` (`VISIBLE`, `HIDDEN`, `SILHOUETTE`, `PROFILE`,
//! `CENTER`, `HATCH`), exact `LINE`, `ARC`, `CIRCLE`, `LWPOLYLINE`, and
//! `POLYLINE`/`VERTEX`/`SEQEND` entities, and extracts closed 2D `Profile`s with
//! outer CCW and nested CW holes.

mod annotations;
mod drawing_polish;
mod flat_pattern;
mod gdt;
pub mod pmi_render;
mod reader;
mod writer;

use std::fmt;

use cadio_model::drawing::LinetypeSemantic;
use cadio_model::{Point2, Unit};

pub use crate::contour2d::{DEFAULT_PROFILE_CHORD_TOLERANCE_MM, ProfileImportReport};
pub use annotations::{DxfSheetError, dxf_resolved_sheet_text, write_dxf_resolved_sheet};
pub use flat_pattern::{
    FlatPatternDxfOutput, dxf_flat_pattern_output, dxf_flat_pattern_text, write_dxf_flat_pattern,
};
pub use gdt::{
    DatumSymbol, DimensionalTolerance, DrawingGdtOverlay, FeatureControlFrame, GdtCharacteristic,
    TolerancedDimension, ViewGdtAnnotations,
};
pub use pmi_render::{
    dxf_resolved_sheet_text_with_pmi, emit_projected_pmi_dxf, write_dxf_resolved_sheet_with_pmi,
};
pub use reader::{
    dxf_to_profiles, dxf_to_profiles_with_report, read_dxf, read_dxf_profiles,
    read_dxf_profiles_with_report, read_dxf_profiles_with_unit, read_dxf_str,
};
pub use writer::{
    dxf_engineering_drawing_annotated_text, dxf_engineering_drawing_text, dxf_profile_text,
    dxf_projection_text, dxf_sheet_text, write_dxf_engineering_drawing_annotated,
    write_dxf_profile, write_dxf_projection, write_dxf_sheet,
};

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
/// DXF R12 layer name for sheet metal flat-pattern closed outer perimeter and interior cut loops.
pub const LAYER_OUTER_CUT: &str = "OUTER_CUT";
/// DXF R12 layer name for sheet metal corner bend relief cutout contours.
pub const LAYER_RELIEF_CUT: &str = "RELIEF_CUT";
/// DXF R12 layer name for sheet metal upward bend centerlines.
pub const LAYER_BEND_UP: &str = "BEND_UP";
/// DXF R12 layer name for sheet metal downward bend centerlines.
pub const LAYER_BEND_DOWN: &str = "BEND_DOWN";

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
        rotation_deg: f64,
        /// DXF group 72 horizontal text justification (`0` = left/start, `1` = center, `2` = right).
        halign: u8,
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

pub(crate) fn mm_per(unit: Unit) -> f64 {
    match unit {
        Unit::Millimetre => 1.0,
        Unit::Centimetre => 10.0,
        Unit::Metre => 1000.0,
        Unit::Inch => 25.4,
    }
}

pub(crate) fn is_full_circle(from: Point2, to: Point2, radius: f64) -> bool {
    from.distance(to) <= 1e-9 * (1.0 + radius.abs())
}
